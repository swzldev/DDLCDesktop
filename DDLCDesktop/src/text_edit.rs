//! A single-line text editing model: caret, selection, undo and IME composition.
//!
//! It knows nothing about windows, keys or drawing. The shell turns key presses into
//! [`EditCommand`]s, and the UI draws [`TextBuffer::view`]. All positions are byte
//! offsets that always sit on grapheme-cluster boundaries, so the caret never lands
//! inside an accented letter or an emoji.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// Where a caret movement goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

/// One editing operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditCommand {
    /// Types or pastes text, replacing the selection.
    Insert(String),
    /// Deletes the selection, or the grapheme (or word) before the caret.
    Backspace {
        word: bool,
    },
    /// Deletes the selection, or the grapheme (or word) after the caret.
    Delete {
        word: bool,
    },
    /// Moves the caret; with `select` the selection grows instead of collapsing.
    Move {
        motion: Motion,
        select: bool,
    },
    SelectAll,
    Clear,
    Undo,
    Redo,
}

/// What to draw for an edit field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditView {
    /// The text with any IME composition shown at the caret.
    pub text: String,
    /// Caret position in `text`.
    pub caret: usize,
    pub selection: Option<Range<usize>>,
    /// Text still being composed by an input method (drawn underlined).
    pub composition: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    text: String,
    caret: usize,
    anchor: Option<usize>,
}

/// What the last edit was, so runs of typing undo as one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Typing,
    Other,
}

const UNDO_LIMIT: usize = 100;

#[derive(Debug, Clone, Default)]
pub struct TextBuffer {
    text: String,
    caret: usize,
    /// The other end of the selection, if there is one.
    anchor: Option<usize>,
    max_chars: Option<usize>,
    /// IME composition text and its caret (byte offset within it).
    composition: Option<(String, Option<usize>)>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<EditKind>,
}

impl TextBuffer {
    /// A buffer holding at most `max_chars` characters. No field is capped any more (long
    /// text scrolls), so only the tests use it.
    #[cfg(test)]
    pub fn with_limit(max_chars: usize) -> Self {
        Self {
            max_chars: Some(max_chars),
            ..Self::default()
        }
    }

    /// Replaces the contents (caret at the end) and forgets the undo history.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.caret = 0;
        self.anchor = None;
        self.composition = None;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        self.insert_filtered(text);
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Takes the contents out, leaving the buffer empty.
    pub fn take(&mut self) -> String {
        let text = std::mem::take(&mut self.text);
        self.set_text("");
        text
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|range| &self.text[range])
    }

    fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor?;
        (anchor != self.caret).then(|| anchor.min(self.caret)..anchor.max(self.caret))
    }

    /// Removes and returns the selected text.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected_text()?.to_string();
        self.apply(EditCommand::Backspace { word: false });
        Some(text)
    }

    /// Sets (or with an empty string, clears) the IME composition shown at the caret.
    pub fn set_composition(&mut self, text: &str, caret: Option<usize>) {
        self.composition = (!text.is_empty()).then(|| (text.to_string(), caret));
    }

    pub fn view(&self) -> EditView {
        let Some((composing, inner)) = &self.composition else {
            return EditView {
                text: self.text.clone(),
                caret: self.caret,
                selection: self.selection(),
                composition: None,
            };
        };
        // While composing, the composition replaces the selection visually.
        let (start, end) = self
            .selection()
            .map_or((self.caret, self.caret), |r| (r.start, r.end));
        let mut text = String::with_capacity(self.text.len() + composing.len());
        text.push_str(&self.text[..start]);
        text.push_str(composing);
        text.push_str(&self.text[end..]);
        EditView {
            text,
            caret: start + inner.unwrap_or(composing.len()).min(composing.len()),
            selection: None,
            composition: Some(start..start + composing.len()),
        }
    }

    pub fn apply(&mut self, command: EditCommand) {
        match command {
            EditCommand::Insert(text) => {
                self.record(EditKind::Typing);
                self.delete_selection();
                self.insert_filtered(&text);
            }
            EditCommand::Backspace { word } => {
                let target = if word {
                    self.word_left()
                } else {
                    self.grapheme_left()
                };
                self.delete_towards(target);
            }
            EditCommand::Delete { word } => {
                let target = if word {
                    self.word_right()
                } else {
                    self.grapheme_right()
                };
                self.delete_towards(target);
            }
            EditCommand::Move { motion, select } => self.move_caret(motion, select),
            EditCommand::SelectAll => {
                self.anchor = Some(0);
                self.caret = self.text.len();
                self.last_edit = None;
            }
            EditCommand::Clear => {
                if !self.text.is_empty() {
                    self.record(EditKind::Other);
                    self.text.clear();
                    self.caret = 0;
                    self.anchor = None;
                }
            }
            EditCommand::Undo => self.restore(true),
            EditCommand::Redo => self.restore(false),
        }
    }

    // ----------------------------------------------------------------------------------

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            caret: self.caret,
            anchor: self.anchor,
        }
    }

    /// Saves an undo point before an edit. Consecutive typing shares one undo point.
    fn record(&mut self, kind: EditKind) {
        let continues = kind == EditKind::Typing && self.last_edit == Some(EditKind::Typing);
        if !continues {
            self.undo.push(self.snapshot());
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = Some(kind);
    }

    fn restore(&mut self, undo: bool) {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(state) = from.pop() else {
            return;
        };
        to.push(Snapshot {
            text: std::mem::replace(&mut self.text, state.text),
            caret: self.caret,
            anchor: self.anchor,
        });
        self.caret = state.caret;
        self.anchor = state.anchor;
        self.last_edit = None;
    }

    fn insert_filtered(&mut self, text: &str) {
        let room = self.max_chars.map_or(usize::MAX, |max| {
            max.saturating_sub(self.text.chars().count())
        });
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        let mut end = filtered
            .char_indices()
            .nth(room)
            .map_or(filtered.len(), |(i, _)| i);
        if end < filtered.len() {
            // The limit cut the input short: don't split a grapheme cluster.
            end = filtered
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .take_while(|&i| i <= end)
                .last()
                .unwrap_or(0);
        }
        let clean = &filtered[..end];
        self.text.insert_str(self.caret, clean);
        self.caret += clean.len();
        self.anchor = None;
    }

    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.caret = range.start;
        self.text.replace_range(range, "");
        self.anchor = None;
        true
    }

    fn delete_towards(&mut self, target: usize) {
        if self.selection().is_none() && target == self.caret {
            return;
        }
        self.record(EditKind::Other);
        if !self.delete_selection() {
            let range = self.caret.min(target)..self.caret.max(target);
            self.caret = range.start;
            self.text.replace_range(range, "");
        }
    }

    fn move_caret(&mut self, motion: Motion, select: bool) {
        self.last_edit = None;
        let selection = self.selection();
        let target = match (motion, &selection, select) {
            // Left/Right with a selection just collapses it to that side.
            (Motion::Left, Some(r), false) => r.start,
            (Motion::Right, Some(r), false) => r.end,
            (Motion::Left, ..) => self.grapheme_left(),
            (Motion::Right, ..) => self.grapheme_right(),
            (Motion::WordLeft, ..) => self.word_left(),
            (Motion::WordRight, ..) => self.word_right(),
            (Motion::Home, ..) => 0,
            (Motion::End, ..) => self.text.len(),
        };
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = target;
    }

    fn grapheme_left(&self) -> usize {
        self.text[..self.caret]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn grapheme_right(&self) -> usize {
        self.text[self.caret..]
            .graphemes(true)
            .next()
            .map_or(self.caret, |g| self.caret + g.len())
    }

    /// Start of the word before the caret (skipping any spaces first).
    fn word_left(&self) -> usize {
        self.text[..self.caret]
            .split_word_bound_indices()
            .rev()
            .find(|(_, word)| !word.trim().is_empty())
            .map_or(0, |(i, _)| i)
    }

    /// End of the word after the caret (skipping any spaces first).
    fn word_right(&self) -> usize {
        self.text[self.caret..]
            .split_word_bound_indices()
            .find(|(_, word)| !word.trim().is_empty())
            .map_or(self.text.len(), |(i, word)| self.caret + i + word.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use EditCommand as E;

    fn buffer(text: &str) -> TextBuffer {
        let mut b = TextBuffer::with_limit(170);
        b.set_text(text);
        b
    }

    fn mv(motion: Motion, select: bool) -> EditCommand {
        E::Move { motion, select }
    }

    #[test]
    fn insert_filters_control_characters_and_respects_the_limit() {
        let mut b = TextBuffer::with_limit(5);
        b.apply(E::Insert("a\nb\tc".into()));
        assert_eq!(b.text(), "abc");
        b.apply(E::Insert("xyz".into()));
        assert_eq!(b.text(), "abcxy");
    }

    #[test]
    fn caret_moves_by_grapheme_and_inserts_in_place() {
        let mut b = buffer("ae\u{301}b"); // "aéb" with a combining accent
        b.apply(mv(Motion::Left, false));
        b.apply(mv(Motion::Left, false));
        assert_eq!(b.view().caret, 1, "the accent stays with its letter");
        b.apply(E::Insert("X".into()));
        assert_eq!(b.text(), "aXe\u{301}b");
        b.apply(E::Delete { word: false });
        assert_eq!(b.text(), "aXb");
    }

    #[test]
    fn word_deletion_and_movement() {
        let mut b = buffer("hello big world");
        b.apply(E::Backspace { word: true });
        assert_eq!(b.text(), "hello big ");
        b.apply(E::Backspace { word: true });
        assert_eq!(b.text(), "hello ");
        b.apply(mv(Motion::Home, false));
        b.apply(E::Delete { word: true });
        assert_eq!(b.text(), " ");
        b.set_text("one two");
        b.apply(mv(Motion::Home, false));
        b.apply(mv(Motion::WordRight, false));
        assert_eq!(b.view().caret, 3);
    }

    #[test]
    fn selection_is_replaced_cut_and_collapsed() {
        let mut b = buffer("hello world");
        b.apply(mv(Motion::WordLeft, true));
        assert_eq!(b.selected_text(), Some("world"));
        b.apply(E::Insert("there".into()));
        assert_eq!(b.text(), "hello there");

        b.apply(E::SelectAll);
        assert_eq!(b.cut().as_deref(), Some("hello there"));
        assert_eq!(b.text(), "");

        b.set_text("abc");
        b.apply(mv(Motion::Home, true));
        b.apply(mv(Motion::Right, false));
        assert_eq!((b.view().caret, b.selected_text()), (3, None));
    }

    #[test]
    fn typing_undoes_as_one_step() {
        let mut b = buffer("");
        for c in ["h", "i", "!"] {
            b.apply(E::Insert(c.into()));
        }
        b.apply(E::Backspace { word: false });
        assert_eq!(b.text(), "hi");
        b.apply(E::Undo);
        assert_eq!(b.text(), "hi!");
        b.apply(E::Undo);
        assert_eq!(b.text(), "");
        b.apply(E::Redo);
        assert_eq!(b.text(), "hi!");
    }

    #[test]
    fn composition_is_shown_at_the_caret() {
        let mut b = buffer("ab");
        b.apply(mv(Motion::Left, false));
        b.set_composition("に", None);
        let view = b.view();
        assert_eq!(view.text, "aにb");
        assert_eq!(view.composition, Some(1..4));
        assert_eq!(view.caret, 4);
        assert_eq!(b.text(), "ab", "composition is not part of the text");
    }
}
