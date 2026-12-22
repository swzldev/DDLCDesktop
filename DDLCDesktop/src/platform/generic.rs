//! Cross-platform presenter (macOS / Linux) using a transparent winit window + softbuffer.
//!
//! Note: per-pixel click-through is a Windows-only feature for now; on other platforms the
//! whole (square) window receives clicks.

use std::num::NonZeroU32;
use std::sync::Arc;

use anyhow::anyhow;
use tiny_skia::Pixmap;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::window::Window;

use super::{Geometry, Presenter};

pub struct SoftbufferPresenter {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
}

impl SoftbufferPresenter {
    pub fn new(window: Arc<Window>) -> anyhow::Result<Self> {
        let context = softbuffer::Context::new(window.clone()).map_err(|e| anyhow!("{e}"))?;
        let surface =
            softbuffer::Surface::new(&context, window.clone()).map_err(|e| anyhow!("{e}"))?;
        Ok(Self { window, surface })
    }
}

impl Presenter for SoftbufferPresenter {
    fn present(&mut self, pixels: &Pixmap, geometry: Option<Geometry>) -> bool {
        if let Some(g) = geometry {
            self.window
                .set_outer_position(PhysicalPosition::new(g.x, g.y));
            let _ = self
                .window
                .request_inner_size(PhysicalSize::new(g.size, g.size));
        }
        let (Some(w), Some(h)) = (
            NonZeroU32::new(pixels.width()),
            NonZeroU32::new(pixels.height()),
        ) else {
            return false;
        };
        if let Err(e) = self.surface.resize(w, h) {
            log::error!("softbuffer resize failed: {e}");
            return false;
        }
        let Ok(mut buffer) = self.surface.buffer_mut() else {
            return false;
        };
        for (dst, src) in buffer.iter_mut().zip(pixels.data().chunks_exact(4)) {
            // premultiplied ARGB
            *dst = (src[3] as u32) << 24
                | (src[0] as u32) << 16
                | (src[1] as u32) << 8
                | src[2] as u32;
        }
        if let Err(e) = buffer.present() {
            log::error!("softbuffer present failed: {e}");
            return false;
        }
        true
    }

    fn show(&mut self, focus: bool) {
        self.window.set_visible(true);
        if focus {
            self.window.focus_window();
        }
    }

    fn hide(&mut self) {
        self.window.set_visible(false);
    }
}
