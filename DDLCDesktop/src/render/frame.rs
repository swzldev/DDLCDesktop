//! A declarative description of one rendered frame.
//!
//! The UI layer builds a [`Frame`] from application state; the [`super::Renderer`] turns
//! it into pixels. Because frames are plain comparable data, the shell can skip rendering
//! entirely when nothing changed (the original redrew at full frame rate forever).
//!
//! All positions and sizes are normalised to the (square) window size, as in the original.

use std::ops::Range;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Rgba = Rgba::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    /// Scaled to the full window width (keeping aspect ratio), top-left at `(x, y)`.
    FitWidth { x: f32, y: f32 },
    /// Stretched into the given rectangle.
    Stretch { x: f32, y: f32, w: f32, h: f32 },
    /// Nine-slice scaled into the given rectangle (Ren'Py's `Frame`): the `borders` of the
    /// source image keep their size while the middle stretches. `scale` is the size of one
    /// source pixel, in window units.
    Frame {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        borders: Borders,
        scale: f32,
    },
}

/// Fixed-size edges of a nine-slice image, in source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Borders {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Borders {
    pub const NONE: Borders = Borders::new(0, 0, 0, 0);

    pub const fn new(left: u32, top: u32, right: u32, bottom: u32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
}

/// An image stacked on a sprite, and how far it is moved right and down.
pub type Layer = (PathBuf, (i64, i64));

#[derive(Debug, Clone, PartialEq)]
pub struct SpriteItem {
    pub path: PathBuf,
    pub placement: Placement,
    /// Colour multiplier: 1.0 draws the image as is, lower values darken it.
    pub brightness: f32,
    /// Images of the same size stacked on top of `path` before it is scaled, like the
    /// game builds its character sprites. Scaling the pieces one by one would leave thin
    /// see-through seams where they meet.
    pub layers: Vec<Layer>,
}

impl SpriteItem {
    pub fn new(path: PathBuf, placement: Placement) -> Self {
        Self {
            path,
            placement,
            brightness: 1.0,
            layers: Vec::new(),
        }
    }

    /// The same sprite with `layers` stacked on top (see [`SpriteItem::layers`]).
    pub fn with_layers(mut self, layers: Vec<Layer>) -> Self {
        self.layers = layers;
        self
    }

    /// The same sprite drawn at `brightness` (see [`SpriteItem::brightness`]).
    pub fn with_brightness(mut self, brightness: f32) -> Self {
        self.brightness = brightness.clamp(0.0, 1.0);
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextItem {
    pub text: String,
    /// Centre of the layout box.
    pub center: (f32, f32),
    /// Size of the layout box. Text wraps at the box width and starts at its top.
    pub size: (f32, f32),
    /// Font size in hundredths of the window size (the original's unit).
    pub font_size: f32,
    pub align: Align,
    pub color: Rgba,
    /// Outline colour and thickness in pixels.
    pub outline: Option<(Rgba, f32)>,
    /// Caret and selection, for text being edited.
    pub marks: Option<TextMarks>,
}

/// Editing decorations drawn with a [`TextItem`]. Offsets are bytes into its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMarks {
    pub caret: usize,
    pub selection: Option<Range<usize>>,
    /// Text still being composed by an input method.
    pub underline: Option<Range<usize>>,
}

/// A rectangle in window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DrawItem {
    Sprite(SpriteItem),
    Text(TextItem),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Window size in pixels.
    pub size: u32,
    /// Static layers (character + textbox). Cached by the renderer between frames.
    pub base: Vec<SpriteItem>,
    /// Everything drawn on top, in order.
    pub overlay: Vec<DrawItem>,
}

/// Converts a font size in the original's units into pixels for a window size.
pub fn font_px(window_size: u32, font_size: f32) -> f32 {
    window_size as f32 / 100.0 * font_size
}
