//! Turns key presses into what they mean for the app (editing commands, shortcuts,
//! choice picks). Pure, so the bindings are unit-testable.

use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::text_edit::{EditCommand, Motion};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    Edit(EditCommand),
    Submit,
    Cancel,
    Copy,
    Cut,
    Paste,
    /// A number key: picks that (1-based) choice.
    Choose(usize),
}

/// A key press, reduced to what the bindings need.
pub struct KeyPress<'a> {
    /// The key as typed (after Shift / layout).
    pub logical: &'a Key,
    /// The key ignoring modifiers (so Ctrl+V is still "v").
    pub base: &'a Key,
    /// Text the key produced, if any.
    pub text: Option<&'a str>,
    pub modifiers: ModifiersState,
}

/// What a key press does. Several actions can apply (a digit both types and picks a
/// choice); the controller ignores whichever isn't relevant at the moment.
pub fn actions(key: &KeyPress<'_>) -> Vec<KeyAction> {
    use EditCommand as E;
    use KeyAction as A;

    let m = key.modifiers;
    let shift = m.shift_key();
    // AltGr arrives as Ctrl+Alt on Windows: that's typing, not a shortcut.
    let ctrl = m.control_key() && !m.alt_key();
    let word = ctrl;
    let mv = |motion| {
        A::Edit(E::Move {
            motion,
            select: shift,
        })
    };

    if let Key::Named(named) = key.logical {
        let action = match named {
            NamedKey::Enter => Some(A::Submit),
            NamedKey::Escape => Some(A::Cancel),
            NamedKey::Backspace => Some(A::Edit(E::Backspace { word })),
            NamedKey::Delete => Some(A::Edit(E::Delete { word })),
            NamedKey::ArrowLeft if ctrl => Some(mv(Motion::WordLeft)),
            NamedKey::ArrowRight if ctrl => Some(mv(Motion::WordRight)),
            NamedKey::ArrowLeft => Some(mv(Motion::Left)),
            NamedKey::ArrowRight => Some(mv(Motion::Right)),
            NamedKey::Home | NamedKey::ArrowUp => Some(mv(Motion::Home)),
            NamedKey::End | NamedKey::ArrowDown => Some(mv(Motion::End)),
            NamedKey::Copy => Some(A::Copy),
            NamedKey::Cut => Some(A::Cut),
            NamedKey::Paste => Some(A::Paste),
            NamedKey::Undo => Some(A::Edit(E::Undo)),
            NamedKey::Redo => Some(A::Edit(E::Redo)),
            NamedKey::Insert if shift => Some(A::Paste),
            _ => None,
        };
        if let Some(action) = action {
            return vec![action];
        }
    }

    if ctrl {
        let Key::Character(c) = key.base else {
            return Vec::new();
        };
        let action = match c.to_lowercase().as_str() {
            "a" => A::Edit(E::SelectAll),
            "c" => A::Copy,
            "x" => A::Cut,
            "v" => A::Paste,
            "z" if shift => A::Edit(E::Redo),
            "z" => A::Edit(E::Undo),
            "y" => A::Edit(E::Redo),
            _ => return Vec::new(),
        };
        return vec![action];
    }

    let mut out = Vec::new();
    if let Key::Character(c) = key.logical
        && let Some(digit) = c.chars().next().and_then(|c| c.to_digit(10))
        && !m.alt_key()
    {
        out.push(A::Choose(digit as usize));
    }
    if let Some(text) = key.text.filter(|t| !t.chars().all(char::is_control)) {
        out.push(A::Edit(E::Insert(text.to_string())));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use EditCommand as E;
    use winit::keyboard::SmolStr;

    fn press(logical: Key, text: Option<&str>, modifiers: ModifiersState) -> Vec<KeyAction> {
        let base = match &logical {
            Key::Character(c) => Key::Character(SmolStr::new(c.to_lowercase())),
            other => other.clone(),
        };
        actions(&KeyPress {
            logical: &logical,
            base: &base,
            text,
            modifiers,
        })
    }

    fn ch(c: &str) -> Key {
        Key::Character(SmolStr::new(c))
    }

    #[test]
    fn shortcuts() {
        let ctrl = ModifiersState::CONTROL;
        assert_eq!(press(ch("v"), Some("\u{16}"), ctrl), [KeyAction::Paste]);
        assert_eq!(press(ch("a"), None, ctrl), [KeyAction::Edit(E::SelectAll)]);
        assert_eq!(
            press(ch("Z"), None, ctrl | ModifiersState::SHIFT),
            [KeyAction::Edit(E::Redo)]
        );
        assert_eq!(
            press(Key::Named(NamedKey::Backspace), None, ctrl),
            [KeyAction::Edit(E::Backspace { word: true })]
        );
        assert_eq!(
            press(
                Key::Named(NamedKey::ArrowLeft),
                None,
                ctrl | ModifiersState::SHIFT
            ),
            [KeyAction::Edit(E::Move {
                motion: Motion::WordLeft,
                select: true
            })]
        );
    }

    #[test]
    fn typing() {
        assert_eq!(
            press(ch("A"), Some("A"), ModifiersState::SHIFT),
            [KeyAction::Edit(E::Insert("A".into()))]
        );
        // AltGr (Ctrl+Alt) still types
        assert_eq!(
            press(
                ch("@"),
                Some("@"),
                ModifiersState::CONTROL | ModifiersState::ALT
            ),
            [KeyAction::Edit(E::Insert("@".into()))]
        );
        assert_eq!(
            press(ch("2"), Some("2"), ModifiersState::empty()),
            [KeyAction::Choose(2), KeyAction::Edit(E::Insert("2".into()))]
        );
        assert_eq!(
            press(
                Key::Named(NamedKey::Enter),
                Some("\r"),
                ModifiersState::empty()
            ),
            [KeyAction::Submit]
        );
    }
}
