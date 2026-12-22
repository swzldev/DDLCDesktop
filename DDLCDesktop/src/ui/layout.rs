//! Positions of the textbox buttons, choice menus and popup options, in normalised window
//! coordinates.
//! Pure functions of text sizes, so they are unit-testable.

/// Axis-aligned rectangle in normalised coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

/// A laid-out text label.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelBox {
    /// Centre of the text layout box.
    pub center: (f32, f32),
    /// Size of the text layout box.
    pub size: (f32, f32),
    /// Clickable / hoverable area.
    pub hit: Rect,
}

pub mod metrics {
    //! The original's layout constants.

    pub const BUTTON_FONT: f32 = 2.2;
    pub const BUTTON_PAD: f32 = 0.01;
    pub const BUTTONS_Y: f32 = 0.855;
    /// Room kept free at each end of the row, where the arrows are when it scrolls.
    pub const BUTTONS_MARGIN: f32 = 0.05;

    pub const DIALOGUE_FONT: f32 = 2.6;
    pub const DIALOGUE_CENTER: (f32, f32) = (0.5, 0.88);
    pub const DIALOGUE_SIZE: (f32, f32) = (0.91, 0.3);
    pub const DIALOGUE_OUTLINE: f32 = 5.0;

    pub const TEXTBOX_Y: f32 = 0.7;
    /// How bright the character is drawn while a choice menu or popup covers her.
    pub const DIMMED_CHARACTER_BRIGHTNESS: f32 = 0.75;

    /// How far to each side two characters stand, and how bright the one who listens is.
    pub const VISIT_OFFSET: f32 = 0.18;
    pub const LISTENER_BRIGHTNESS: f32 = 0.7;

    pub const POPUP_W: f32 = 0.6;
    pub const POPUP_H: f32 = 0.25;
    pub const POPUP_X: f32 = 0.5 - POPUP_W / 2.0;
    pub const POPUP_Y: f32 = 0.5 - POPUP_H / 2.0;
    pub const POPUP_MESSAGE_FONT: f32 = 3.0;
    pub const POPUP_MESSAGE_MIN_FONT: f32 = 1.8;
    /// From the top of the message to the options below it.
    pub const POPUP_MESSAGE_MAX_H: f32 = 0.12;
    pub const POPUP_MESSAGE_CENTER: (f32, f32) = (0.5, 0.51);
    pub const POPUP_MESSAGE_SIZE: (f32, f32) = (POPUP_W - 0.05, 0.2);
    pub const POPUP_OPTION_FONT: f32 = 3.5;
    pub const POPUP_OPTION_PAD: f32 = 0.03;
    pub const POPUP_OPTION_GAP: f32 = 0.02;
    pub const POPUP_OPTIONS_Y: f32 = POPUP_Y + POPUP_H * 0.85;
    pub const POPUP_OPTION_OUTLINE: f32 = 8.0;

    // Choice menus use DDLC's own proportions: the 816px textbox spans the window, so one
    // game pixel is 1/816 of it. Buttons are 400x35 with 22px between them.
    pub const GAME_PX: f32 = 1.0 / 816.0;
    pub const CHOICE_W: f32 = 400.0 * GAME_PX;
    /// Long options widen the whole column up to this.
    pub const CHOICE_MAX_W: f32 = 0.8;
    pub const CHOICE_H: f32 = 35.0 * GAME_PX;
    pub const CHOICE_SPACING: f32 = 22.0 * GAME_PX;
    /// Text padding inside a choice button.
    pub const CHOICE_TEXT_PAD: f32 = 12.0 * GAME_PX;
    pub const CHOICE_TEXT_PAD_Y: f32 = 5.0 * GAME_PX;
    /// `gui.choice_button_borders`: the parts of the background that never stretch.
    pub const CHOICE_BORDERS: crate::render::Borders = crate::render::Borders::new(100, 5, 100, 5);
    /// Where the middle of the column sits (in front of the character's chest).
    pub const CHOICE_CENTER_Y: f32 = 0.42;
    /// The column never reaches lower than this (keeps clear of the textbox).
    pub const CHOICE_MAX_BOTTOM: f32 = TEXTBOX_Y - 0.02;
    pub const CHOICE_FONT: f32 = 2.6;
    /// Long options shrink down to this size before they are allowed to wrap.
    pub const CHOICE_MIN_FONT: f32 = 1.8;
}

use metrics::*;

/// Lays out the textbox buttons in a centred row.
///
/// `sizes` are the measured label sizes, already normalised to the window size.
pub fn button_row(sizes: &[(f32, f32)]) -> Vec<LabelBox> {
    let widths: Vec<f32> = sizes.iter().map(|(w, _)| w + BUTTON_PAD * 2.0).collect();
    let total: f32 = widths.iter().sum();

    let mut x = 0.5 - total / 2.0;
    sizes
        .iter()
        .zip(widths)
        .map(|(&(_, h), w)| {
            let label = LabelBox {
                center: (x + w / 2.0, BUTTONS_Y),
                size: (w, h),
                hit: Rect {
                    left: x + BUTTON_PAD / 2.0,
                    right: x + w - BUTTON_PAD,
                    top: BUTTONS_Y - h / 2.0,
                    bottom: BUTTONS_Y + h / 2.0,
                },
            };
            x += w;
            label
        })
        .collect()
}

/// The buttons to show of a row that may be too long for the window: all of them, or as
/// many as fit from number `first` on, which is corrected if it is too high.
pub fn visible_buttons(sizes: &[(f32, f32)], first: &mut usize) -> std::ops::Range<usize> {
    let width = |sizes: &[(f32, f32)]| sizes.iter().map(|(w, _)| w + BUTTON_PAD * 2.0).sum::<f32>();
    let fits = |from: usize, to: usize| width(&sizes[from..to]) <= 1.0 - BUTTONS_MARGIN * 2.0;
    // The furthest it scrolls: until the last button is in view.
    let last_start = (0..sizes.len()).find(|&from| fits(from, sizes.len())).unwrap_or(0);
    *first = (*first).min(last_start);
    let end = (*first..=sizes.len()).rev().find(|&to| fits(*first, to));
    *first..end.unwrap_or(sizes.len())
}

/// The arrow at the left or right end of a row that scrolls.
pub fn scroll_arrow((w, h): (f32, f32), right: bool) -> LabelBox {
    let x = if right { 1.0 - BUTTONS_MARGIN / 2.0 } else { BUTTONS_MARGIN / 2.0 };
    LabelBox {
        center: (x, BUTTONS_Y),
        size: (w + BUTTON_PAD, h),
        hit: Rect {
            left: x - BUTTONS_MARGIN / 2.0,
            right: x + BUTTONS_MARGIN / 2.0,
            top: BUTTONS_Y - h / 2.0,
            bottom: BUTTONS_Y + h / 2.0,
        },
    }
}

/// Lays out the popup option row.
pub fn popup_options(sizes: &[(f32, f32)]) -> Vec<LabelBox> {
    let total: f32 = sizes
        .iter()
        .map(|(w, _)| w + POPUP_OPTION_PAD * 2.0)
        .sum::<f32>()
        + POPUP_OPTION_GAP * sizes.len().saturating_sub(1) as f32;

    let mut x = 0.5 - total / 2.0;
    sizes
        .iter()
        .map(|&(text_w, text_h)| {
            let (w, h) = (
                text_w + POPUP_OPTION_PAD * 2.0,
                text_h + POPUP_OPTION_PAD * 2.0,
            );
            // Text is drawn from the top of its layout box, so the visible label is the
            // top `text_h` of it. The hit area surrounds that label by half the padding on
            // every side.
            let text_top = POPUP_OPTIONS_Y - h / 2.0;
            let margin = POPUP_OPTION_PAD / 2.0;
            let label = LabelBox {
                center: (x + w / 2.0, POPUP_OPTIONS_Y),
                size: (w, h),
                hit: Rect {
                    left: x + POPUP_OPTION_PAD - margin,
                    right: x + POPUP_OPTION_PAD + text_w + margin,
                    top: text_top - margin,
                    bottom: text_top + text_h + margin,
                },
            };
            x += w + POPUP_OPTION_GAP;
            label
        })
        .collect()
}

/// Lays out choice buttons of the given `heights` in a centred column of `width`, like
/// DDLC's choice menu.
///
/// Each box's `size`/`hit` is the whole button; text is centred in it.
pub fn choice_column(heights: &[f32], width: f32) -> Vec<LabelBox> {
    let total =
        heights.iter().sum::<f32>() + heights.len().saturating_sub(1) as f32 * CHOICE_SPACING;
    let left = 0.5 - width / 2.0;
    let mut y = (CHOICE_CENTER_Y - total / 2.0)
        .min(CHOICE_MAX_BOTTOM - total)
        .max(0.0);

    heights
        .iter()
        .map(|&h| {
            let label = LabelBox {
                center: (0.5, y + h / 2.0),
                size: (width, h),
                hit: Rect {
                    left,
                    right: left + width,
                    top: y,
                    bottom: y + h,
                },
            };
            y += h + CHOICE_SPACING;
            label
        })
        .collect()
}

/// Marks cut-off text at either end of a scrolled text field.
pub const ELLIPSIS: &str = "…";

/// Characters without a space after which a field may be cut in the middle of a word.
const LONG_RUN: usize = 20;

/// The part of a long edited `text` to show so it fits the textbox: `start..end` (byte
/// offsets at word boundaries) around the caret. `fits` says whether a candidate (with
/// its ellipses) fits. Without the caret near the end, the end is cut too.
pub fn visible_window(text: &str, caret: usize, mut fits: impl FnMut(&str) -> bool) -> (usize, usize) {
    use unicode_segmentation::UnicodeSegmentation;
    if fits(text) {
        return (0, text.len());
    }
    let shown = |start: usize, end: usize| {
        let lead = if start > 0 { ELLIPSIS } else { "" };
        let tail = if end < text.len() { ELLIPSIS } else { "" };
        format!("{lead}{}{tail}", &text[start..end])
    };
    // Word starts, and word ends (plus the text's end).
    let mut starts = vec![0];
    let mut ends = Vec::new();
    let mut prev_space = false;
    // A long run without spaces (a link, Chinese or Japanese) may be cut inside as well.
    let mut run = 0;
    for (i, c) in text.grapheme_indices(true) {
        let space = c.chars().all(char::is_whitespace);
        run = if space { 0 } else { run + 1 };
        if run > LONG_RUN {
            starts.push(i);
            ends.push(i);
            run = 1;
        }
        if prev_space && !space {
            starts.push(i);
        }
        if space && !prev_space {
            ends.push(i);
        }
        prev_space = space;
    }
    ends.push(text.len());

    // Fewer words fit more easily, so both searches are binary: the earliest start that
    // fits with the rest of the text...
    let first_fit = starts.partition_point(|&s| !fits(&shown(s, text.len())));
    if let Some(&start) = starts.get(first_fit).filter(|&&s| s <= caret) {
        return (start, text.len());
    }
    // ...or, with the caret further back, its word first and as much after it as fits.
    let start = starts[starts.partition_point(|&s| s <= caret).saturating_sub(1)];
    let from = ends.partition_point(|&e| e < caret.max(start));
    let fitting = ends[from..].partition_point(|&e| fits(&shown(start, e)));
    let end = ends[from + fitting.saturating_sub(1)].max(caret);
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_without_spaces_scrolls_too() {
        let text = "\u{6587}".repeat(300);
        let fits = |s: &str| s.chars().count() <= 100;
        for caret in [0, 450, text.len()] {
            let (start, end) = visible_window(&text, caret, fits);
            assert!((start..=end).contains(&caret) && end - start <= 300, "{start}..{end}");
        }
    }

    #[test]
    fn long_input_scrolls_to_the_caret() {
        let text = "aa bb cc dd ee ff gg";
        let fits = |s: &str| s.chars().count() <= 9;
        // Short enough: everything.
        assert_eq!(visible_window("aa bb", 5, fits), (0, 5));
        // Caret at the end: the tail that fits.
        let (start, end) = visible_window(text, text.len(), fits);
        assert_eq!(&text[start..end], "ee ff gg"); // "…ee ff gg" is exactly 9
        // Caret at the start: the head that fits, end cut.
        let (start, end) = visible_window(text, 0, fits);
        assert_eq!(&text[start..end], "aa bb cc"); // "aa bb cc…"
        // Caret in the middle stays visible.
        let caret = text.find("dd").unwrap();
        let (start, end) = visible_window(text, caret, fits);
        assert!(start <= caret && caret <= end, "{start}..{end}");
        assert_eq!(&text[start..end], "dd ee");
    }

    #[test]
    fn popup_option_hit_covers_the_whole_label() {
        let (text_w, text_h) = (0.05, 0.04);
        let options = popup_options(&[(text_w, text_h), (text_w, text_h)]);
        let b = options[0];
        // where the label's glyphs are drawn: horizontally centred, from the box top
        let left = b.center.0 - text_w / 2.0;
        let top = b.center.1 - b.size.1 / 2.0;
        for corner in [
            (left, top),
            (left + text_w, top),
            (left, top + text_h),
            (left + text_w, top + text_h),
        ] {
            assert!(b.hit.contains(corner), "{corner:?} not clickable");
        }
        // neighbouring options never overlap
        assert!(options[0].hit.right < options[1].hit.left);
    }

    #[test]
    fn choice_column_is_centred_and_clear_of_the_textbox() {
        let few = choice_column(&[CHOICE_H, CHOICE_H * 2.0, CHOICE_H], CHOICE_W);
        assert_eq!(few.len(), 3);
        let middle = (few[0].hit.top + few[2].hit.bottom) / 2.0;
        assert!((middle - CHOICE_CENTER_Y).abs() < 1e-6);
        assert!((few[1].hit.top - few[0].hit.bottom - CHOICE_SPACING).abs() < 1e-6);
        assert!((few[1].size.1 - CHOICE_H * 2.0).abs() < 1e-6);
        assert!(few.iter().all(|b| (b.center.0 - 0.5).abs() < 1e-6));
        assert!((few[0].hit.right - few[0].hit.left - CHOICE_W).abs() < 1e-6);

        // many options get pushed up rather than covering the textbox
        let many = choice_column(&[CHOICE_H; 8], CHOICE_W);
        assert!(many.last().unwrap().hit.bottom <= CHOICE_MAX_BOTTOM + 1e-6);
        assert!(many[0].hit.top >= 0.0);
    }

    #[test]
    fn a_long_button_row_scrolls_to_both_ends() {
        let short = [(0.1, 0.03); 3];
        let mut first = 2;
        assert_eq!(visible_buttons(&short, &mut first), 0..3);
        assert_eq!(first, 0, "nothing to scroll");

        let long = [(0.13, 0.03); 9]; // 0.15 each with padding: 6 fit
        assert_eq!(visible_buttons(&long, &mut first), 0..6);
        first = 1;
        assert_eq!(visible_buttons(&long, &mut first), 1..7);
        first = 50;
        assert_eq!(visible_buttons(&long, &mut first), 3..9);
        assert_eq!(first, 3);
        for label in button_row(&long[3..9]) {
            assert!(label.hit.left >= scroll_arrow((0.01, 0.03), false).hit.right);
            assert!(label.hit.right <= scroll_arrow((0.01, 0.03), true).hit.left);
        }
        assert_eq!(visible_buttons(&[], &mut 0), 0..0);
    }

    #[test]
    fn button_row_is_centred_and_contiguous() {
        let row = button_row(&[(0.1, 0.03), (0.2, 0.03)]);
        assert_eq!(row.len(), 2);
        let total = 0.1 + 0.2 + 4.0 * BUTTON_PAD;
        let left = row[0].center.0 - row[0].size.0 / 2.0;
        assert!((left - (0.5 - total / 2.0)).abs() < 1e-6);
        let right = row[1].center.0 + row[1].size.0 / 2.0;
        assert!((right - (0.5 + total / 2.0)).abs() < 1e-6);
        assert!(row[0].hit.contains(row[0].center));
        assert!(!row[0].hit.contains(row[1].center));
    }
}
