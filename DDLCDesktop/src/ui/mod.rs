//! Turns controller state into a [`Frame`] (what to draw) plus a [`HitMap`] (what is
//! clickable where). Look-and-feel constants live here and in [`layout`].

pub mod layout;
mod sprites;

use crate::controller::{ButtonAction, Controller, Look};
use crate::render::TextEngine;
use crate::render::{
    Align, DrawItem, Frame, Placement, Rgba, SpriteItem, TextItem, TextMarks, font_px,
};
use layout::{LabelBox, metrics::*};
pub use sprites::SpriteResolver;

mod colors {
    use crate::render::Rgba;

    pub const BUTTON: Rgba = Rgba::new(0.333, 0.137, 0.137, 1.0);
    pub const BUTTON_HOVER: Rgba = Rgba::new(1.0, 1.0, 1.0, 0.65);
    pub const BUTTON_DISABLED: Rgba = Rgba::new(0.333, 0.137, 0.137, 0.35);
    /// `#502F3F`
    pub const DIALOGUE_OUTLINE: Rgba = Rgba::new(0.314, 0.184, 0.247, 1.0);
    pub const POPUP_OPTION_OUTLINE: Rgba = Rgba::new(0.733, 0.333, 0.6, 1.0);
    pub const POPUP_OPTION_OUTLINE_HOVER: Rgba = Rgba::new(1.0, 0.666, 0.8, 1.0);
    /// DDLC's choice button text: `#000`, `#fa9` when hovered.
    pub const CHOICE_TEXT: Rgba = Rgba::new(0.0, 0.0, 0.0, 1.0);
    pub const CHOICE_TEXT_HOVER: Rgba = Rgba::new(1.0, 0.666, 0.6, 1.0);
}

/// Something clickable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Button {
        action: ButtonAction,
        enabled: bool,
    },
    /// Option `n` (0-based) of the open choice menu.
    Choice(usize),
    PopupOption(usize),
    /// An arrow of a button row that scrolls: one button to the left (-1) or right (1).
    ScrollButtons(isize),
}

/// Clickable regions of the last built frame.
#[derive(Debug, Default, Clone)]
pub struct HitMap {
    regions: Vec<(layout::Rect, Hit)>,
}

impl HitMap {
    pub fn hit(&self, point: (f32, f32)) -> Option<Hit> {
        self.regions
            .iter()
            .find(|(rect, _)| rect.contains(point))
            .map(|(_, hit)| *hit)
    }
}

/// Everything the frame builder needs besides the controller.
pub struct FrameContext<'a> {
    pub text: &'a mut TextEngine,
    pub sprites: &'a mut SpriteResolver,
    /// Cursor position in normalised window coordinates, if over the window.
    pub cursor: Option<(f32, f32)>,
    /// The first textbox button shown when there are too many for the window. Corrected here
    /// if it is too high.
    pub first_button: &'a mut usize,
}

/// Measures labels and converts the result to normalised units.
fn measure(
    text: &mut TextEngine,
    labels: &[String],
    font_size: f32,
    window: u32,
) -> Vec<(f32, f32)> {
    let px = font_px(window, font_size);
    let s = window as f32;
    labels
        .iter()
        .map(|label| {
            let (w, h) = text.measure(label, px);
            (w / s, h / s)
        })
        .collect()
}

/// How one choice option is sized (normalised units).
struct ChoiceLabel {
    /// Width shared by every button in the column.
    width: f32,
    button_height: f32,
    font_size: f32,
    text_size: (f32, f32),
}

/// Sizes a choice menu so every option fits: the column widens for long options (up to
/// [`CHOICE_MAX_W`]), then the shared font shrinks (down to [`CHOICE_MIN_FONT`]), and only
/// then do options wrap onto taller buttons.
fn fit_choices(text: &mut TextEngine, options: &[String], window: u32) -> Vec<ChoiceLabel> {
    let s = window as f32;
    let natural = |text: &mut TextEngine, font: f32| -> f32 {
        options
            .iter()
            .map(|o| text.measure(o, font_px(window, font)).0 / s)
            .fold(0.0, f32::max)
    };

    let widest = natural(text, CHOICE_FONT);
    let width = (widest + CHOICE_TEXT_PAD * 2.0).clamp(CHOICE_W, CHOICE_MAX_W);
    let room = width - CHOICE_TEXT_PAD * 2.0;
    let font_size = if widest <= room || widest <= 0.0 {
        CHOICE_FONT
    } else {
        (CHOICE_FONT * room / widest).max(CHOICE_MIN_FONT)
    };

    options
        .iter()
        .map(|option| {
            let (_, h) = text.measure_wrapped(option, font_px(window, font_size), Some(room * s));
            let text_h = h / s;
            ChoiceLabel {
                width,
                button_height: (text_h + CHOICE_TEXT_PAD_Y * 2.0).max(CHOICE_H),
                font_size,
                text_size: (room, text_h),
            }
        })
        .collect()
}

fn text_item(text: &str, b: &LabelBox, font_size: f32, color: Rgba) -> TextItem {
    TextItem {
        text: text.to_string(),
        center: b.center,
        size: b.size,
        font_size,
        align: Align::Center,
        color,
        outline: None,
        marks: None,
    }
}

pub fn build_frame(controller: &Controller, ctx: FrameContext<'_>) -> (Frame, HitMap) {
    let stage = controller.stage();
    let size = stage.size.max(1);
    // Outline thickness scales with window size relative to the screen (as originally).
    let outline_scale = size as f32 / stage.display_width.max(1) as f32;
    let popup = controller.popup();
    let hover = |b: &LabelBox| ctx.cursor.is_some_and(|c| b.hit.contains(c));

    let mut overlay = Vec::new();
    let mut hits = HitMap::default();

    // character (dimmed behind an open choice menu or popup) + textbox
    let brightness = if controller.choices().is_some() || popup.is_some() {
        DIMMED_CHARACTER_BRIGHTNESS
    } else {
        1.0
    };
    let mut person = |look: &Look, x: f32, brightness: f32| {
        // One image, like the game's sprites: both body halves and the head, stacked at
        // full size, then scaled.
        let sprites = ctx.sprites.character(look);
        SpriteItem::new(sprites.body_left, Placement::FitWidth { x, y: 0.0 })
            .with_layers(vec![sprites.body_right, sprites.head])
            .with_brightness(brightness)
    };
    let mut base = match controller.visitor() {
        None => vec![person(controller.look(), 0.0, brightness)],
        // Side by side, with the one who listens a little darker and behind the other.
        Some((visitor, visitor_speaks)) => {
            let light = |speaks: bool| if speaks { brightness } else { brightness * LISTENER_BRIGHTNESS };
            let host = person(controller.look(), -VISIT_OFFSET, light(!visitor_speaks));
            let guest = person(visitor, VISIT_OFFSET, light(visitor_speaks));
            if visitor_speaks { vec![host, guest] } else { vec![guest, host] }
        }
    };
    base.push(SpriteItem::new(
        ctx.sprites.textbox(),
        Placement::FitWidth {
            x: 0.0,
            y: TEXTBOX_Y,
        },
    ));

    // textbox buttons
    let buttons = controller.buttons();
    let labels: Vec<String> = buttons.iter().map(|b| b.label.clone()).collect();
    let sizes = measure(ctx.text, &labels, BUTTON_FONT, size);
    let shown = layout::visible_buttons(&sizes, ctx.first_button);
    if shown.len() < buttons.len() {
        let arrows = [("<", -1, shown.start > 0), (">", 1, shown.end < buttons.len())];
        for (label, step, enabled) in arrows {
            let b = layout::scroll_arrow(
                measure(ctx.text, &[label.to_string()], BUTTON_FONT, size)[0],
                step > 0,
            );
            let color = match (enabled, popup.is_none() && hover(&b)) {
                (false, _) => colors::BUTTON_DISABLED,
                (true, true) => colors::BUTTON_HOVER,
                (true, false) => colors::BUTTON,
            };
            overlay.push(DrawItem::Text(text_item(label, &b, BUTTON_FONT, color)));
            if popup.is_none() {
                hits.regions.push((b.hit, Hit::ScrollButtons(step)));
            }
        }
    }
    let boxes = layout::button_row(&sizes[shown.clone()]);
    for (button, b) in buttons[shown].iter().zip(&boxes) {
        // buttons don't react while a popup is open
        let hovered = popup.is_none() && hover(b);
        let color = if !button.enabled {
            colors::BUTTON_DISABLED
        } else if hovered {
            colors::BUTTON_HOVER
        } else {
            colors::BUTTON
        };
        overlay.push(DrawItem::Text(text_item(
            &button.label,
            b,
            BUTTON_FONT,
            color,
        )));
        if popup.is_none() {
            hits.regions.push((
                b.hit,
                Hit::Button {
                    action: button.action,
                    enabled: button.enabled,
                },
            ));
        }
    }

    // dialogue, or the text field being edited in its place
    let dialogue_item = |text: String, marks: Option<TextMarks>| {
        DrawItem::Text(TextItem {
            text,
            center: DIALOGUE_CENTER,
            size: DIALOGUE_SIZE,
            font_size: DIALOGUE_FONT,
            align: Align::Left,
            color: Rgba::WHITE,
            outline: Some((colors::DIALOGUE_OUTLINE, DIALOGUE_OUTLINE * outline_scale)),
            marks,
        })
    };
    if let Some(field) = controller.edit_field() {
        let view = &field.view;
        // Long input scrolls: show the 3 lines around the caret that fit above the
        // textbox buttons, with "…" where text is hidden.
        let px = font_px(size, DIALOGUE_FONT);
        let width = DIALOGUE_SIZE.0 * size as f32;
        let max_height = ctx.text.measure("Ag", px).1 * 3.0 + 1.0;
        let (start, end) = layout::visible_window(&view.text, view.caret, |shown| {
            let text = format!("{}{shown}", field.prefix);
            ctx.text.measure_wrapped(&text, px, Some(width)).1 <= max_height
        });
        let lead = if start > 0 { layout::ELLIPSIS } else { "" };
        let tail = if end < view.text.len() { layout::ELLIPSIS } else { "" };
        let base = field.prefix.len() + lead.len();
        let at = |offset: usize| base + offset.clamp(start, end) - start;
        // no caret while a popup has the keyboard
        let marks = controller.is_editing().then(|| TextMarks {
            caret: at(view.caret),
            selection: view.selection.clone().map(|r| at(r.start)..at(r.end)),
            underline: view.composition.clone().map(|r| at(r.start)..at(r.end)),
        });
        overlay.push(dialogue_item(
            format!("{}{lead}{}{tail}", field.prefix, &view.text[start..end]),
            marks,
        ));
    } else {
        let dialogue = controller.dialogue();
        if dialogue.has_text() {
            overlay.push(dialogue_item(dialogue.visible().to_string(), None));
        }
    }

    // choice menu, in front of the character (hidden by the controller while a popup is open)
    if let Some(choice) = controller.choices() {
        let labels = fit_choices(ctx.text, &choice.options, size);
        let heights: Vec<f32> = labels.iter().map(|l| l.button_height).collect();
        let boxes = layout::choice_column(&heights, labels.first().map_or(CHOICE_W, |l| l.width));
        for (i, ((option, label), b)) in choice.options.iter().zip(&labels).zip(&boxes).enumerate()
        {
            let hovered = hover(b);
            overlay.push(DrawItem::Sprite(SpriteItem::new(
                ctx.sprites.choice_button(hovered),
                Placement::Frame {
                    x: b.hit.left,
                    y: b.hit.top,
                    w: b.size.0,
                    h: b.size.1,
                    borders: CHOICE_BORDERS,
                    scale: GAME_PX,
                },
            )));
            overlay.push(DrawItem::Text(TextItem {
                text: option.clone(),
                center: b.center,
                size: label.text_size,
                font_size: label.font_size,
                align: Align::Center,
                color: if hovered {
                    colors::CHOICE_TEXT_HOVER
                } else {
                    colors::CHOICE_TEXT
                },
                outline: None,
                marks: None,
            }));
            hits.regions.push((b.hit, Hit::Choice(i)));
        }
    }

    // popup
    if let Some(popup) = popup {
        overlay.push(DrawItem::Sprite(SpriteItem::new(
            ctx.sprites.popup_frame(),
            Placement::Stretch {
                x: POPUP_X,
                y: POPUP_Y,
                w: POPUP_W,
                h: POPUP_H,
            },
        )));
        // Longer messages get smaller, or they would run into the options.
        let mut font_size = POPUP_MESSAGE_FONT;
        let width = POPUP_MESSAGE_SIZE.0 * size as f32;
        while font_size > POPUP_MESSAGE_MIN_FONT
            && ctx.text.measure_wrapped(&popup.message, font_px(size, font_size), Some(width)).1
                > POPUP_MESSAGE_MAX_H * size as f32
        {
            font_size -= 0.1;
        }
        overlay.push(DrawItem::Text(TextItem {
            text: popup.message.clone(),
            center: POPUP_MESSAGE_CENTER,
            size: POPUP_MESSAGE_SIZE,
            font_size,
            align: Align::Center,
            color: Rgba::BLACK,
            outline: None,
            marks: None,
        }));

        let boxes =
            layout::popup_options(&measure(ctx.text, &popup.options, POPUP_OPTION_FONT, size));
        for (i, (option, b)) in popup.options.iter().zip(&boxes).enumerate() {
            let stroke = if hover(b) {
                colors::POPUP_OPTION_OUTLINE_HOVER
            } else {
                colors::POPUP_OPTION_OUTLINE
            };
            let mut item = text_item(option, b, POPUP_OPTION_FONT, Rgba::WHITE);
            item.outline = Some((stroke, POPUP_OPTION_OUTLINE * outline_scale));
            overlay.push(DrawItem::Text(item));
            hits.regions.push((b.hit, Hit::PopupOption(i)));
        }
    }

    (
        Frame {
            size,
            base,
            overlay,
        },
        hits,
    )
}

