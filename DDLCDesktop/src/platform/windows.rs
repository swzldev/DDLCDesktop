//! Windows presenter using a layered window (`WS_EX_LAYERED` + `UpdateLayeredWindow`).

use std::ptr;
use std::sync::Arc;

use anyhow::{Context, bail};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, HTCLIENT, IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW,
    SW_SHOWNOACTIVATE, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WM_NCHITTEST, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
};
use winit::window::Window;

use super::{Area, Geometry, Presenter};

/// A 32-bit top-down DIB section selected into a memory DC.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl Surface {
    fn new(width: u32, height: u32) -> anyhow::Result<Self> {
        // SAFETY: standard GDI object creation; every object is released in Drop.
        unsafe {
            let screen = GetDC(ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            ReleaseDC(ptr::null_mut(), screen);
            if dc.is_null() {
                bail!("CreateCompatibleDC failed");
            }

            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                bail!("CreateDIBSection failed");
            }
            let previous = SelectObject(dc, bitmap);
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    /// Copies premultiplied RGBA into the DIB's premultiplied BGRA.
    fn write(&mut self, pixmap: &Pixmap) {
        let len = (self.width * self.height * 4) as usize;
        // SAFETY: the DIB section is exactly width*height*4 bytes and lives as long as self.
        let dst = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        for (d, s) in dst.chunks_exact_mut(4).zip(pixmap.data().chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: these handles were created in `new` and are only freed here.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub struct LayeredPresenter {
    // Keeps the window alive for as long as we use its handle.
    _window: Arc<Window>,
    hwnd: HWND,
    surface: Option<Surface>,
    /// The last update failed.
    failing: bool,
}

impl LayeredPresenter {
    pub fn new(window: Arc<Window>) -> anyhow::Result<Self> {
        let hwnd = match window.window_handle().context("no window handle")?.as_raw() {
            RawWindowHandle::Win32(handle) => handle.hwnd.get() as HWND,
            _ => bail!("not a Win32 window"),
        };
        // SAFETY: hwnd is a valid window owned by `window`.
        unsafe {
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            // Layered: per-pixel alpha + hit testing. Tool window: no taskbar/alt-tab entry
            // (winit adds WS_EX_APPWINDOW, which would override that).
            SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                (ex_style | (WS_EX_LAYERED | WS_EX_TOOLWINDOW) as isize)
                    & !(WS_EX_APPWINDOW as isize),
            );
            // Like the original popup window: no minimise/maximise boxes, so Win+M and
            // friends leave the character on screen.
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                style & !((WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as isize),
            );
            if SetWindowSubclass(hwnd, Some(hit_test_proc), HIT_TEST_SUBCLASS_ID, 0) == 0 {
                bail!("SetWindowSubclass failed");
            }
        }
        Ok(Self {
            _window: window,
            hwnd,
            surface: None,
            failing: false,
        })
    }
}

const HIT_TEST_SUBCLASS_ID: usize = 1;

/// winit leaves `WM_NCHITTEST` to `DefWindowProc`, which reports `HTNOWHERE` for this
/// borderless layered window, so no mouse input would ever arrive. Every opaque pixel is
/// client area; fully transparent pixels are already skipped by layered-window hit
/// testing before this is asked, which is what gives per-pixel click-through.
unsafe extern "system" fn hit_test_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_NCHITTEST {
        return HTCLIENT as LRESULT;
    }
    // SAFETY: forwarding the original message unchanged.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

impl Presenter for LayeredPresenter {
    fn present(&mut self, pixels: &Pixmap, geometry: Option<Geometry>) -> bool {
        let (w, h) = (pixels.width(), pixels.height());
        if self
            .surface
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h)
        {
            self.surface = match Surface::new(w, h) {
                Ok(surface) => Some(surface),
                Err(e) => {
                    log::error!("Failed to create window surface: {e}");
                    return false;
                }
            };
        }
        let surface = self.surface.as_mut().expect("created above");
        surface.write(pixels);

        let size = SIZE {
            cx: w as i32,
            cy: h as i32,
        };
        let src = POINT { x: 0, y: 0 };
        let dst = geometry.map(|g| POINT { x: g.x, y: g.y });
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: all pointers reference locals that outlive the call.
        let ok = unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                ptr::null_mut(),
                dst.as_ref().map_or(ptr::null(), |p| p as *const POINT),
                &size,
                surface.dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            )
        };
        // Fails while the desktop is locked, for one: say so once, not every frame.
        if ok == 0 && !self.failing {
            log::warn!(
                "UpdateLayeredWindow failed: {}",
                std::io::Error::last_os_error()
            );
        }
        self.failing = ok == 0;
        ok != 0
    }

    fn show(&mut self, focus: bool) {
        // SAFETY: valid hwnd.
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                // SW_SHOW does not un-minimise a window.
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            if focus {
                ShowWindow(self.hwnd, SW_SHOW);
                SetForegroundWindow(self.hwnd);
            } else {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    fn hide(&mut self) {
        // SAFETY: valid hwnd.
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

fn window_handle(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

pub fn work_area(window: Option<&Window>) -> Option<Area> {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromPoint, MonitorFromWindow,
    };
    // SAFETY: plain queries; `info` outlives the call.
    unsafe {
        let monitor = match window.and_then(window_handle) {
            Some(hwnd) => MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        let r = info.rcWork;
        Some(Area {
            left: r.left,
            top: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        })
    }
}

pub fn claim_single_instance() -> Option<Box<dyn Fn() + Send>> {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, INFINITE, SetEvent, WaitForSingleObject,
    };
    let name: Vec<u16> = "Local\\DDLCDesktop.Show\0".encode_utf16().collect();
    // SAFETY: `name` is null-terminated. The handle is kept until the process ends, which
    // is what marks this copy as running.
    unsafe {
        let event = CreateEventW(ptr::null(), 0, 0, name.as_ptr());
        if event.is_null() {
            log::warn!("Couldn't check for another copy: {}", std::io::Error::last_os_error());
            return Some(Box::new(|| std::thread::park()));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            SetEvent(event);
            return None;
        }
        let event = event as usize;
        Some(Box::new(move || {
            WaitForSingleObject(event as _, INFINITE);
        }))
    }
}

/// How long without a key press or mouse move counts as away.
const AWAY_AFTER_MS: u32 = 10 * 60 * 1000;

/// See [`super::user_is_free`].
pub fn user_is_free() -> bool {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
        SHQueryUserNotificationState,
    };

    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let mut state = 0;
    // SAFETY: both only write to the local passed in.
    let (away, asked) = unsafe {
        let known = GetLastInputInfo(&mut input) != 0;
        let idle = GetTickCount().wrapping_sub(input.dwTime);
        (known && idle > AWAY_AFTER_MS, SHQueryUserNotificationState(&mut state) >= 0)
    };
    let busy = [QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN];
    !away && !(asked && busy.contains(&state))
}
