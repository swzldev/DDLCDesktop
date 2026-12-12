//! CPU rendering of [`Frame`]s into a premultiplied RGBA pixmap.
//!
//! Rendering is platform independent; getting the pixels on screen is the job of
//! [`crate::platform::Presenter`].

pub mod frame;
mod sprites;
pub mod text;

use std::path::Path;

use tiny_skia::{Pixmap, PixmapPaint};

pub use frame::{
    Align, Borders, DrawItem, Frame, PixelRect, Placement, Rgba, SpriteItem, TextItem, TextMarks,
    font_px,
};
use sprites::SpriteCache;
pub use text::TextEngine;

pub struct Renderer {
    text: TextEngine,
    sprites: SpriteCache,
    /// Cached static layer and what it was built from.
    base: Option<(u32, Vec<SpriteItem>, Pixmap)>,
    canvas: Pixmap,
    /// Where the text caret was drawn in the last rendered frame.
    caret: Option<PixelRect>,
}

impl Renderer {
    pub fn new(font_dir: &Path) -> Self {
        Self {
            text: TextEngine::new(font_dir),
            sprites: SpriteCache::default(),
            base: None,
            canvas: Pixmap::new(1, 1).expect("1x1 pixmap"),
            caret: None,
        }
    }

    /// Where the text caret is on screen (window pixels), if one was drawn last frame.
    pub fn caret(&self) -> Option<PixelRect> {
        self.caret
    }

    /// Text measurement for layout.
    pub fn text(&mut self) -> &mut TextEngine {
        &mut self.text
    }

    /// Size in pixels of an image file (for layout). `None` if it can't be loaded.
    pub fn image_size(&mut self, path: &Path) -> Option<(u32, u32)> {
        self.sprites
            .original(path)
            .map(|img| (img.width(), img.height()))
    }

    pub fn render(&mut self, frame: &Frame) -> &Pixmap {
        let size = frame.size.max(1);

        let base_valid =
            matches!(&self.base, Some((s, items, _)) if *s == size && *items == frame.base);
        if !base_valid {
            let mut base = Pixmap::new(size, size).expect("valid size");
            for item in &frame.base {
                self.draw_sprite(&mut base, size, item);
            }
            self.base = Some((size, frame.base.clone(), base));
        }

        if self.canvas.width() != size || self.canvas.height() != size {
            self.canvas = Pixmap::new(size, size).expect("valid size");
        }
        let base = &self.base.as_ref().expect("base built above").2;
        self.canvas.data_mut().copy_from_slice(base.data());

        let mut canvas = std::mem::replace(&mut self.canvas, Pixmap::new(1, 1).expect("1x1"));
        self.caret = None;
        for item in &frame.overlay {
            match item {
                DrawItem::Sprite(sprite) => self.draw_sprite(&mut canvas, size, sprite),
                DrawItem::Text(text) => self.draw_text(&mut canvas, size, text),
            }
        }
        self.canvas = canvas;
        &self.canvas
    }

    fn draw_sprite(&mut self, canvas: &mut Pixmap, size: u32, item: &SpriteItem) {
        let s = size as f32;
        let (x, y, w, h) = match item.placement {
            Placement::FitWidth { x, y } => {
                let Some((iw, ih)) = self.image_size(&item.path) else {
                    return;
                };
                let h = (ih as f32 * s / iw.max(1) as f32).round();
                (x * s, y * s, s, h)
            }
            Placement::Stretch { x, y, w, h } => (x * s, y * s, w * s, h * s),
            Placement::Frame { x, y, w, h, .. } => (x * s, y * s, w * s, h * s),
        };
        let (w, h) = (w.round() as u32, h.round() as u32);
        if w == 0 || h == 0 {
            return;
        }
        let pixmap = match item.placement {
            Placement::Frame { borders, scale, .. } => {
                self.sprites.framed(&item.path, w, h, borders, scale * s)
            }
            _ if !item.layers.is_empty() => self
                .sprites
                .composite(&item.path, &item.layers)
                .and_then(|path| self.sprites.scaled(&path, w, h)),
            _ => self.sprites.scaled(&item.path, w, h),
        };
        let pixmap = pixmap.map(|p| darken(p, item.brightness));
        if let Some(pixmap) = pixmap {
            canvas.draw_pixmap(
                x.round() as i32,
                y.round() as i32,
                pixmap.as_ref().as_ref(),
                &PixmapPaint::default(),
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }

    fn draw_text(&mut self, canvas: &mut Pixmap, size: u32, item: &TextItem) {
        let s = size as f32;
        let (cx, cy) = item.center;
        let (w, h) = item.size;
        let caret = self.text.draw(
            canvas,
            item,
            ((cx - w / 2.0) * s, (cy - h / 2.0) * s),
            w * s,
            font_px(size, item.font_size),
        );
        self.caret = caret.or(self.caret);
    }
}

/// `pixmap` with its colour channels multiplied by `brightness` (alpha unchanged).
fn darken(pixmap: std::sync::Arc<Pixmap>, brightness: f32) -> std::sync::Arc<Pixmap> {
    if brightness >= 1.0 {
        return pixmap;
    }
    let mut dark = (*pixmap).clone();
    let scale = (brightness.max(0.0) * 256.0) as u16;
    for px in dark.data_mut().chunks_exact_mut(4) {
        // premultiplied, so scaling RGB alone keeps the pixel valid
        for c in &mut px[..3] {
            *c = ((*c as u16 * scale) >> 8) as u8;
        }
    }
    std::sync::Arc::new(dark)
}
