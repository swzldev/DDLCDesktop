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

pub trait Presenter {
    /// Shows `pixels` in the window. When `geometry` is `Some`, the window is also moved and
    /// resized to it (atomically with the new content, where the platform allows).
    fn present(&mut self, pixels: &Pixmap, geometry: Option<Geometry>);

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
