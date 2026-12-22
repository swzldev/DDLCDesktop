//! In-game style choice menus: a column of option buttons shown in front of the character,
//! like DDLC's `menu:` choices.
//!
//! Like [`super::input::TextInput`], a menu is opened with a *purpose* that decides what
//! happens when an option is picked, so new flows only need a new [`ChoicePurpose`]
//! variant and a match arm in [`Controller::pick_choice`].

use super::{Controller, Menu};
use crate::ai::Interaction;

/// What a choice menu is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoicePurpose {
    /// Actions suggested by the AI ("Choice" input mode).
    AiAction,
    /// Words for the poem game.
    PoemWord,
}

/// An open choice menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceMenu {
    pub purpose: ChoicePurpose,
    pub options: Vec<String>,
    /// Text kept in the textbox while the menu is open (usually the line that led to it).
    pub prompt: String,
}

impl Controller {
    /// The choice menu to draw, if one is open and nothing covers it.
    pub fn choices(&self) -> Option<&ChoiceMenu> {
        let visible = self.popup.is_none()
            && self.text_input.is_none()
            && matches!(self.menu, Menu::Main | Menu::Setup);
        self.choice.as_ref().filter(|_| visible)
    }

    /// Opens a choice menu. With `show_prompt`, the textbox switches to the prompt at once
    /// (otherwise whatever is being said stays, e.g. the line still being typed).
    pub(super) fn open_choice(
        &mut self,
        purpose: ChoicePurpose,
        options: Vec<String>,
        prompt: String,
        show_prompt: bool,
    ) {
        if show_prompt {
            self.dialogue.say_immediately(&prompt);
        }
        self.choice = Some(ChoiceMenu {
            purpose,
            options,
            prompt,
        });
    }

    /// Re-shows the open menu's prompt (e.g. after returning from settings).
    pub(super) fn show_choice_prompt(&mut self) {
        if let Some(choice) = &self.choice {
            let prompt = choice.prompt.clone();
            self.dialogue.say_immediately(&prompt);
        }
    }

    /// The user picked option `index` (0-based), by clicking it or with a number key.
    pub fn pick_choice(&mut self, index: usize) {
        let Some(choice) = self.choices() else {
            return;
        };
        let Some(text) = choice.options.get(index).cloned() else {
            return;
        };
        let purpose = choice.purpose;
        self.choice = None;

        match purpose {
            ChoicePurpose::AiAction => self.begin_think(Interaction::ChoiceMade {
                text,
                index: index + 1,
            }),
            ChoicePurpose::PoemWord => self.pick_poem_word(text),
        }
    }
}
