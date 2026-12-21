//! Platform-specific window plumbing: getting rendered pixels onto a transparent window
//! and showing/hiding/moving it.
//!
//! * Windows: a *layered* window updated with `UpdateLayeredWindow`. This gives per-pixel
//!   transparency **and** per-pixel click-through (clicks on transparent pixels go to the
//!   windows behind) natively, replacing the original's D3D11 + Direct2D + DirectComposition
//!   pipeline *plus* a second hidden alpha-map pass.
//! * Elsewhere: a transparent winit window presented with `softbuffer`.

#[cfg(not(windows))]
mod generic;
#[cfg(windows)]
mod windows;

use std::sync::Arc;

use tiny_skia::Pixmap;
use winit::window::Window;

/// Window geometry in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub size: u32,
}

/// The usable part of a monitor (without the taskbar), in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// The usable area of the monitor `window` is on, or of the main one without a window.
/// `None` where the platform can't tell.
pub fn work_area(window: Option<&Window>) -> Option<Area> {
    #[cfg(windows)]
    {
        windows::work_area(window)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// Makes this the only running copy: two would overwrite each other's settings, history
/// and memories. `None` if there is one already, which is then asked to show itself.
/// Otherwise the result waits for such a request each time it is called.
pub fn claim_single_instance() -> Option<Box<dyn Fn() + Send>> {
    #[cfg(windows)]
    {
        windows::claim_single_instance()
    }
    #[cfg(not(windows))]
    {
        Some(Box::new(|| std::thread::park()))
    }
}

pub trait Presenter {
    /// Shows `pixels` in the window. When `geometry` is `Some`, the window is also moved and
    /// resized to it (atomically with the new content, where the platform allows). Returns
    /// whether it worked.
    fn present(&mut self, pixels: &Pixmap, geometry: Option<Geometry>) -> bool;

    /// Shows the window; `focus` also activates it.
    fn show(&mut self, focus: bool);

    fn hide(&mut self);
}

/// Prepares a freshly created (still invisible) window and returns its presenter.
pub fn create_presenter(window: Arc<Window>) -> anyhow::Result<Box<dyn Presenter>> {
    #[cfg(windows)]
    {
        Ok(Box::new(windows::LayeredPresenter::new(window)?))
    }
    #[cfg(not(windows))]
    {
        Ok(Box::new(generic::SoftbufferPresenter::new(window)?))
    }
}

/// Shows a blocking error dialog (used for fatal errors).
pub fn fatal_dialog(message: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Fatal Error")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// Whether the user is at the computer and nothing is full screen (a game, a film, a
/// presentation), so it's fine to start talking to them.
pub fn user_is_free() -> bool {
    #[cfg(windows)]
    {
        windows::user_is_free()
    }
    #[cfg(not(windows))]
    {
        true
    }
}
