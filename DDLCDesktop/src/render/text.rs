//! Text shaping and rasterisation with cosmic-text.
//!
//! Fonts are loaded straight from the game's extracted font files (`assets/gui/font`), so
//! nothing has to be installed system-wide any more. System fonts are still loaded as a
//! fallback (e.g. for non-Latin languages).

use std::collections::HashMap;
use std::path::Path;

use std::ops::Range;

use cosmic_text::{
    Attrs, Buffer, Command, Cursor, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent,
};
use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Paint, Path as SkPath, PathBuilder, Pixmap,
    PixmapPaint, Rect, Stroke, Transform,
};

use super::frame::{Align, PixelRect, Rgba, TextItem};

/// Preferred font families, in order (Aller is the game's dialogue font).
const FONT_PREFERENCE: [&str; 3] = ["Aller", "Segoe UI", "Arial"];
/// Background of selected text (DDLC's pink-purple accent).
const SELECTION: Rgba = Rgba::new(0.733, 0.333, 0.6, 0.6);
/// Number of offset copies used to draw outlines when a glyph has no vector outline
/// (e.g. colour emoji). Normal text gets a real stroke instead.
const OUTLINE_SAMPLES: usize = 16;

pub struct TextEngine {
    fonts: FontSystem,
    swash: SwashCache,
    family: Option<String>,
    /// Line height as a multiple of the font size.
    line_height: f32,
    measure_cache: HashMap<(String, u32, Option<u32>), (f32, f32)>,
}

/// A rasterised block of text: an alpha coverage mask positioned in canvas pixels.
struct Coverage {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

impl TextEngine {
    pub fn new(font_dir: &Path) -> Self {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        if font_dir.is_dir() {
            db.load_fonts_dir(font_dir);
        } else {
            log::warn!(
                "Font directory {} not found; using system fonts",
                font_dir.display()
            );
        }

        let has_family = |name: &str| {
            db.faces()
                .any(|face| face.families.iter().any(|(family, _)| family == name))
        };
        let family = FONT_PREFERENCE
            .iter()
            .find(|name| has_family(name))
            .map(|name| name.to_string());
        log::info!(
            "Using font family: {}",
            family.as_deref().unwrap_or("<system sans-serif>")
        );

        let mut fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        let line_height = family
            .as_deref()
            .and_then(|name| line_height_factor(&mut fonts, name))
            .unwrap_or(1.2);

        Self {
            fonts,
            swash: SwashCache::new(),
            family,
            line_height,
            measure_cache: HashMap::new(),
        }
    }

    fn layout(&mut self, text: &str, px: f32, width: Option<f32>, align: Align) -> Buffer {
        let px = px.max(1.0);
        let metrics = Metrics::new(px, px * self.line_height);
        let align = match align {
            Align::Left => cosmic_text::Align::Left,
            Align::Center => cosmic_text::Align::Center,
        };
        let attrs = Attrs::new().family(match &self.family {
            Some(name) => Family::Name(name),
            None => Family::SansSerif,
        });

        let mut buffer = Buffer::new(&mut self.fonts, metrics);
        {
            let mut b = buffer.borrow_with(&mut self.fonts);
            b.set_size(width, None);
            b.set_text(text, &attrs, Shaping::Advanced, Some(align));
            b.shape_until_scroll(false);
        }
        buffer
    }

    /// Size of a single unwrapped block of text, in pixels.
    pub fn measure(&mut self, text: &str, px: f32) -> (f32, f32) {
        self.measure_wrapped(text, px, None)
    }

    /// Size of a block of text wrapped at `width` pixels (`None` = no wrapping).
    pub fn measure_wrapped(&mut self, text: &str, px: f32, width: Option<f32>) -> (f32, f32) {
        let key = (
            text.to_string(),
            (px * 100.0) as u32,
            width.map(|w| (w * 100.0) as u32),
        );
        if let Some(size) = self.measure_cache.get(&key) {
            return *size;
        }
        let buffer = self.layout(text, px, width, Align::Left);
        let mut width: f32 = 0.0;
        let mut height: f32 = 0.0;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
        }
        if self.measure_cache.len() > 512 {
            self.measure_cache.clear();
        }
        self.measure_cache.insert(key, (width, height));
        (width, height)
    }

    /// Draws `item` with its layout box's top-left at `(left, top)` and the given width,
    /// at `px` pixels per em. Returns where the caret was drawn, if the item has one.
    pub fn draw(
        &mut self,
        canvas: &mut Pixmap,
        item: &TextItem,
        (left, top): (f32, f32),
        width: f32,
        px: f32,
    ) -> Option<PixelRect> {
        let buffer = self.layout(&item.text, px, Some(width.max(1.0)), item.align);
        let marks = item.marks.as_ref();
        let outline = item.outline;

        if let Some(range) = marks.and_then(|m| m.selection.clone()) {
            for (x, y, w, h) in spans(&buffer, &item.text, range) {
                fill_rect(canvas, left + x, top + y, w, h, SELECTION);
            }
        }

        let stroked = match outline {
            Some((stroke, thickness)) if !item.text.is_empty() => self
                .glyph_paths(&buffer, (left, top))
                .map(|path| draw_stroked(canvas, &path, item.color, stroke, thickness))
                .is_some(),
            _ => false,
        };
        if !item.text.is_empty() && !stroked {
            let pad = outline.map_or(0.0, |(_, t)| t).ceil() as i32 + 1;
            if let Some(coverage) = self.rasterize(&buffer, (left, top), pad) {
                if let Some((stroke, thickness)) = outline {
                    let mask = tinted(&coverage, stroke);
                    for i in 0..OUTLINE_SAMPLES {
                        let angle = std::f32::consts::TAU * i as f32 / OUTLINE_SAMPLES as f32;
                        let (dx, dy) = (angle.cos() * thickness, angle.sin() * thickness);
                        blit(
                            canvas,
                            &mask,
                            coverage.x as f32 + dx,
                            coverage.y as f32 + dy,
                        );
                    }
                }
                let fill = tinted(&coverage, item.color);
                blit(canvas, &fill, coverage.x as f32, coverage.y as f32);
            }
        }

        let marks = marks?;
        if let Some(range) = marks.underline.clone() {
            let thickness = (px * 0.06).max(1.0);
            for (x, y, w, h) in spans(&buffer, &item.text, range) {
                fill_rect(
                    canvas,
                    left + x,
                    top + y + h * 0.9,
                    w,
                    thickness,
                    item.color,
                );
            }
        }

        // the caret: a thin bar in the text colour, outlined like the text
        let (x, y, h) = caret_position(&buffer, &item.text, marks.caret, px * self.line_height);
        let caret = PixelRect {
            x: left + x,
            y: top + y,
            w: (px * 0.07).max(1.5),
            h,
        };
        if let Some((stroke, thickness)) = outline {
            let t = thickness * 0.6;
            fill_rect(
                canvas,
                caret.x - t,
                caret.y - t,
                caret.w + 2.0 * t,
                caret.h + 2.0 * t,
                stroke,
            );
        }
        fill_rect(canvas, caret.x, caret.y, caret.w, caret.h, item.color);
        Some(caret)
    }

    /// The vector outlines of every glyph, placed on the canvas. `None` if the text is
    /// empty or any glyph has no outline (e.g. a bitmap emoji), so the caller can fall
    /// back to rasterising.
    fn glyph_paths(&mut self, buffer: &Buffer, origin: (f32, f32)) -> Option<SkPath> {
        let mut path = PathBuilder::new();
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let physical = glyph.physical(origin, 1.0);
                // Same position the rasterised glyph would get: whole pixels plus the
                // subpixel bin. Outlines are y-up from the baseline.
                let x = physical.x as f32 + physical.cache_key.x_bin.as_float();
                let y = run.line_y + physical.y as f32 - physical.cache_key.y_bin.as_float();
                let commands = self
                    .swash
                    .get_outline_commands(&mut self.fonts, physical.cache_key)?;
                let at = |px: f32, py: f32| (x + px, y - py);
                for command in commands {
                    match *command {
                        Command::MoveTo(p) => {
                            let (px, py) = at(p.x, p.y);
                            path.move_to(px, py);
                        }
                        Command::LineTo(p) => {
                            let (px, py) = at(p.x, p.y);
                            path.line_to(px, py);
                        }
                        Command::QuadTo(c, p) => {
                            let ((cx, cy), (px, py)) = (at(c.x, c.y), at(p.x, p.y));
                            path.quad_to(cx, cy, px, py);
                        }
                        Command::CurveTo(c1, c2, p) => {
                            let ((ax, ay), (bx, by), (px, py)) =
                                (at(c1.x, c1.y), at(c2.x, c2.y), at(p.x, p.y));
                            path.cubic_to(ax, ay, bx, by, px, py);
                        }
                        Command::Close => path.close(),
                    }
                }
            }
        }
        path.finish()
    }

    fn rasterize(&mut self, buffer: &Buffer, origin: (f32, f32), pad: i32) -> Option<Coverage> {
        // Collect glyph images with their absolute positions.
        let mut glyphs = Vec::new();
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let physical = glyph.physical(origin, 1.0);
                let Some(image) = self.swash.get_image(&mut self.fonts, physical.cache_key) else {
                    continue;
                };
                let p = image.placement;
                if p.width == 0 || p.height == 0 {
                    continue;
                }
                let x = physical.x + p.left;
                let y = run.line_y as i32 + physical.y - p.top;
                glyphs.push((x, y, image.clone()));
            }
        }
        if glyphs.is_empty() {
            return None;
        }

        let x0 = glyphs.iter().map(|(x, _, _)| *x).min()? - pad;
        let y0 = glyphs.iter().map(|(_, y, _)| *y).min()? - pad;
        let x1 = glyphs
            .iter()
            .map(|(x, _, img)| x + img.placement.width as i32)
            .max()?
            + pad;
        let y1 = glyphs
            .iter()
            .map(|(_, y, img)| y + img.placement.height as i32)
            .max()?
            + pad;
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let mut alpha = vec![0u8; (w * h) as usize];

        for (gx, gy, image) in &glyphs {
            let (iw, ih) = (
                image.placement.width as usize,
                image.placement.height as usize,
            );
            for row in 0..ih {
                let dy = (gy - y0) as usize + row;
                for col in 0..iw {
                    let dx = (gx - x0) as usize + col;
                    let i = row * iw + col;
                    let a = match image.content {
                        SwashContent::Mask => image.data[i],
                        SwashContent::Color => image.data[i * 4 + 3],
                        SwashContent::SubpixelMask => image.data[i * 4],
                    };
                    let dst = &mut alpha[dy * w as usize + dx];
                    *dst = (*dst).max(a);
                }
            }
        }

        Some(Coverage {
            x: x0,
            y: y0,
            width: w,
            height: h,
            alpha,
        })
    }
}

/// Converts a byte offset in `text` to a cosmic-text cursor (line + offset in that line).
fn cursor_at(text: &str, offset: usize) -> Cursor {
    let before = &text[..offset.min(text.len())];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    Cursor::new(before.matches('\n').count(), before.len() - line_start)
}

/// Boxes `(x, y, w, h)` covering a byte range of the laid-out text, one per visual span.
fn spans(buffer: &Buffer, text: &str, range: Range<usize>) -> Vec<(f32, f32, f32, f32)> {
    let (start, end) = (cursor_at(text, range.start), cursor_at(text, range.end));
    buffer
        .layout_runs()
        .flat_map(|run| {
            let (top, height) = (run.line_top, run.line_height);
            run.highlight(start, end)
                .map(move |(x, w)| (x, top, w, height))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// `(x, top, height)` of the caret at byte `offset`, relative to the layout box.
fn caret_position(buffer: &Buffer, text: &str, offset: usize, line_height: f32) -> (f32, f32, f32) {
    let cursor = cursor_at(text, offset);
    let mut line_end = None;
    for run in buffer.layout_runs() {
        if let Some(x) = run.cursor_position(&cursor) {
            return (x, run.line_top, run.line_height);
        }
        if run.line_i == cursor.line {
            // past the last glyph of the line (or an empty line)
            line_end = Some((run.line_w, run.line_top, run.line_height));
        }
    }
    line_end.unwrap_or((0.0, 0.0, line_height))
}

/// Draws text with a real outline: the glyph paths stroked `thickness` pixels out from
/// the glyph edges in `stroke`, then filled with `fill` on top.
fn draw_stroked(canvas: &mut Pixmap, path: &SkPath, fill: Rgba, stroke: Rgba, thickness: f32) {
    let outline = Stroke {
        // A stroke is centred on the edge, so it reaches out by half its width.
        width: thickness * 2.0,
        line_join: LineJoin::Round,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    canvas.stroke_path(path, &paint(stroke), &outline, Transform::identity(), None);
    canvas.fill_path(
        path,
        &paint(fill),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn paint(color: Rgba) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
        (color.a * 255.0).round() as u8,
    );
    paint
}

fn fill_rect(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Rgba) {
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    canvas.fill_rect(rect, &paint(color), Transform::identity(), None);
}

/// Computes `(ascent + descent + line gap) / em` for a font family.
fn line_height_factor(fonts: &mut FontSystem, family: &str) -> Option<f32> {
    let id = fonts.db().query(&fontdb::Query {
        families: &[fontdb::Family::Name(family)],
        ..Default::default()
    })?;
    let font = fonts.get_font(id, fontdb::Weight::NORMAL)?;
    let m = font.metrics();
    (m.units_per_em > 0).then(|| (m.ascent - m.descent + m.leading) / m.units_per_em as f32)
}

/// A premultiplied pixmap of `color` with the coverage mask as alpha.
fn tinted(coverage: &Coverage, color: Rgba) -> Pixmap {
    let mut pixmap = Pixmap::new(coverage.width, coverage.height).expect("non-empty text");
    let data = pixmap.data_mut();
    for (i, &cov) in coverage.alpha.iter().enumerate() {
        if cov == 0 {
            continue;
        }
        let a = color.a * cov as f32 / 255.0;
        data[i * 4] = (color.r * a * 255.0 + 0.5) as u8;
        data[i * 4 + 1] = (color.g * a * 255.0 + 0.5) as u8;
        data[i * 4 + 2] = (color.b * a * 255.0 + 0.5) as u8;
        data[i * 4 + 3] = (a * 255.0 + 0.5) as u8;
    }
    pixmap
}

fn blit(canvas: &mut Pixmap, image: &Pixmap, x: f32, y: f32) {
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    canvas.draw_pixmap(
        0,
        0,
        image.as_ref(),
        &paint,
        Transform::from_translate(x, y),
        None,
    );
}
