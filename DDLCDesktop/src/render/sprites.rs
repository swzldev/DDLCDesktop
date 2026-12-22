//! Image loading and high-quality resampling.
//!
//! Sprites are resampled once per target size (with a proper downscaling filter) and the
//! result cached, instead of being bilinearly squashed every frame as before. This both
//! looks better (no aliasing on the 960px game sprites) and is far cheaper.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbaImage;
use image::imageops::{self, FilterType};
use tiny_skia::{IntSize, Pixmap};

use super::frame::{Borders, Layer};

/// A resampled image: source path, target size and nine-slice borders (source and target).
type ScaledKey = (PathBuf, u32, u32, Borders, Borders);

#[derive(Default)]
pub struct SpriteCache {
    originals: HashMap<PathBuf, Option<Arc<RgbaImage>>>,
    /// Image sizes, which layout asks for long after the image itself was let go.
    sizes: HashMap<PathBuf, Option<(u32, u32)>>,
    /// Stacked images (see [`SpriteCache::stacked`]), under a made-up path.
    composites: HashMap<PathBuf, Arc<RgbaImage>>,
    scaled: HashMap<ScaledKey, Arc<Pixmap>>,
}

const MAX_SCALED_ENTRIES: usize = 48;
/// Each full-size character sprite is a few MB; only recent poses are worth keeping.
const MAX_COMPOSITES: usize = 8;
const MAX_ORIGINALS: usize = 16;

impl SpriteCache {
    /// The size of an image file. `None` if it can't be loaded.
    pub fn size(&mut self, path: &Path) -> Option<(u32, u32)> {
        if let Some(size) = self.sizes.get(path) {
            return *size;
        }
        let size = self.original(path).map(|image| image.dimensions());
        self.sizes.insert(path.to_path_buf(), size);
        size
    }

    /// Loads the original image, unless it is still in memory.
    pub fn original(&mut self, path: &Path) -> Option<Arc<RgbaImage>> {
        if let Some(image) = self.composites.get(path) {
            return Some(image.clone());
        }
        if self.originals.len() >= MAX_ORIGINALS && !self.originals.contains_key(path) {
            // Images that failed to load stay, so each is reported only once.
            self.originals.retain(|_, image| image.is_none());
        }
        self.originals
            .entry(path.to_path_buf())
            .or_insert_with(|| match image::open(path) {
                Ok(img) => Some(Arc::new(img.to_rgba8())),
                Err(e) => {
                    log::error!("Failed to load image {}: {e}", path.display());
                    None
                }
            })
            .clone()
    }

    /// `layers` stacked on top of `base`, each moved by its offset, at full size, then
    /// resampled like [`SpriteCache::scaled`].
    pub fn stacked(
        &mut self,
        base: &Path,
        layers: &[Layer],
        width: u32,
        height: u32,
    ) -> Option<Arc<Pixmap>> {
        let mut key = base.as_os_str().to_owned();
        for (layer, (x, y)) in layers {
            key.push(format!("|{x},{y}|"));
            key.push(layer);
        }
        let key = (PathBuf::from(key), width, height, Borders::NONE, Borders::NONE);
        if let Some(pixmap) = self.scaled.get(&key) {
            return Some(pixmap.clone());
        }
        let key = key.0;
        if self.composites.contains_key(&key) {
            return self.scaled(&key, width, height);
        }

        let mut image = (*self.original(base)?).clone();
        for (layer, (x, y)) in layers {
            if let Some(layer) = self.original(layer) {
                imageops::overlay(&mut image, &*layer, *x, *y);
            }
        }
        if self.composites.len() >= MAX_COMPOSITES {
            self.composites.clear();
        }
        self.composites.insert(key.clone(), Arc::new(image));
        self.scaled(&key, width, height)
    }

    /// The image resampled to exactly `width` x `height`, premultiplied for drawing.
    pub fn scaled(&mut self, path: &Path, width: u32, height: u32) -> Option<Arc<Pixmap>> {
        self.get(path, width, height, Borders::NONE, Borders::NONE)
    }

    /// The image nine-slice scaled to `width` x `height`: its `borders` are drawn at
    /// `border_scale` target pixels per source pixel, and only the middle stretches.
    pub fn framed(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        borders: Borders,
        border_scale: f32,
    ) -> Option<Arc<Pixmap>> {
        let px = |v: u32| (v as f32 * border_scale).round() as u32;
        // Edges may not take up more than the whole target.
        let fit = |a: u32, b: u32, room: u32| {
            let (a, b) = (px(a), px(b));
            if a + b <= room {
                (a, b)
            } else {
                let a = (room as u64 * a as u64 / (a + b).max(1) as u64) as u32;
                (a, room - a)
            }
        };
        let (left, right) = fit(borders.left, borders.right, width);
        let (top, bottom) = fit(borders.top, borders.bottom, height);
        let target = Borders::new(left, top, right, bottom);
        self.get(path, width, height, borders, target)
    }

    fn get(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        source: Borders,
        target: Borders,
    ) -> Option<Arc<Pixmap>> {
        let (width, height) = (width.max(1), height.max(1));
        let key = (path.to_path_buf(), width, height, source, target);
        if let Some(pixmap) = self.scaled.get(&key) {
            return Some(pixmap.clone());
        }

        let original = self.original(path)?;
        let resized = if source == Borders::NONE {
            resize(&original, width, height)
        } else {
            nine_slice(&original, width, height, source, target)
        };
        let pixmap = Arc::new(to_pixmap(resized)?);

        if self.scaled.len() >= MAX_SCALED_ENTRIES {
            // Window size changed a lot; old sizes are unlikely to come back.
            self.scaled.clear();
        }
        self.scaled.insert(key, pixmap.clone());
        Some(pixmap)
    }
}

fn resize(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if image.dimensions() == (width, height) {
        image.clone()
    } else {
        imageops::resize(image, width, height, FilterType::Triangle)
    }
}

/// Splits `image` into a 3x3 grid along `source` and scales each cell into the matching
/// cell of a `width` x `height` image split along `target`.
fn nine_slice(
    image: &RgbaImage,
    width: u32,
    height: u32,
    source: Borders,
    target: Borders,
) -> RgbaImage {
    let (iw, ih) = image.dimensions();
    // Cell boundaries along each axis: [0, first edge, second edge, end].
    let src_x = [
        0,
        source.left.min(iw),
        iw.saturating_sub(source.right).max(source.left.min(iw)),
        iw,
    ];
    let src_y = [
        0,
        source.top.min(ih),
        ih.saturating_sub(source.bottom).max(source.top.min(ih)),
        ih,
    ];
    let dst_x = [0, target.left, width - target.right, width];
    let dst_y = [0, target.top, height - target.bottom, height];

    let mut out = RgbaImage::new(width, height);
    for row in 0..3 {
        for col in 0..3 {
            let (sx, sw) = (src_x[col], src_x[col + 1] - src_x[col]);
            let (sy, sh) = (src_y[row], src_y[row + 1] - src_y[row]);
            let (dx, dw) = (dst_x[col], dst_x[col + 1] - dst_x[col]);
            let (dy, dh) = (dst_y[row], dst_y[row + 1] - dst_y[row]);
            if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
                continue;
            }
            let cell = imageops::crop_imm(image, sx, sy, sw, sh).to_image();
            imageops::replace(&mut out, &resize(&cell, dw, dh), dx as i64, dy as i64);
        }
    }
    out
}

/// Converts straight RGBA into tiny-skia's premultiplied RGBA.
fn to_pixmap(image: RgbaImage) -> Option<Pixmap> {
    let size = IntSize::from_wh(image.width(), image.height())?;
    let mut data = image.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a < 255 {
            px[0] = ((px[0] as u16 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u16 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u16 * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn memory_is_bounded_and_looks_are_reused() {
        let dir = tempfile::tempdir().unwrap();
        let file = |i: usize| dir.path().join(format!("{i}.png"));
        for i in 0..40 {
            RgbaImage::from_pixel(4, 4, Rgba([i as u8, 0, 0, 255])).save(file(i)).unwrap();
        }
        let mut cache = SpriteCache::default();
        let first = cache.stacked(&file(0), &[(file(1), (0, 0))], 2, 2).unwrap();
        assert_eq!(first.data()[0], 1, "the layer is on top");
        assert!(cache.original(&dir.path().join("missing.png")).is_none());
        for i in 2..40 {
            cache.stacked(&file(0), &[(file(i), (0, 0))], 2, 2).unwrap();
        }
        assert!(cache.originals.len() <= MAX_ORIGINALS && cache.composites.len() <= MAX_COMPOSITES);
        assert!(cache.originals.contains_key(&dir.path().join("missing.png")));

        // Seen before: drawn from the finished picture, even with the files gone.
        assert_eq!(cache.size(&file(0)), Some((4, 4)));
        cache.originals.clear();
        cache.composites.clear();
        std::fs::remove_file(file(0)).unwrap();
        assert!(Arc::ptr_eq(&first, &cache.stacked(&file(0), &[(file(1), (0, 0))], 2, 2).unwrap()));
        assert_eq!(cache.size(&file(0)), Some((4, 4)));
    }

    #[test]
    fn nine_slice_keeps_borders_crisp() {
        // 8x4 image: 1px red border around a white middle.
        let border = Rgba([255, 0, 0, 255]);
        let fill = Rgba([255, 255, 255, 255]);
        let image = RgbaImage::from_fn(8, 4, |x, y| {
            if x == 0 || y == 0 || x == 7 || y == 3 {
                border
            } else {
                fill
            }
        });
        let one = Borders::new(1, 1, 1, 1);
        let out = nine_slice(&image, 40, 12, one, one);

        assert_eq!(out.dimensions(), (40, 12));
        // the border stays exactly one pixel wide on every side
        for (x, y) in [(0, 6), (39, 6), (20, 0), (20, 11), (0, 0), (39, 11)] {
            assert_eq!(*out.get_pixel(x, y), border, "({x}, {y})");
        }
        for (x, y) in [(1, 6), (38, 6), (20, 1), (20, 10), (20, 6)] {
            assert_eq!(*out.get_pixel(x, y), fill, "({x}, {y})");
        }
    }
}
