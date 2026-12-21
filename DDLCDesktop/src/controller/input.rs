//! Text entry: the chat box and the "edit a setting" prompts.

use super::api_check::CheckTarget;
use super::{Controller, Menu, Phase, SettingsPage};
use crate::config::{ApiProvider, Config};
use crate::services;
use crate::text_edit::{EditCommand, EditView, TextBuffer};

/// What a settings/setup text prompt is editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputField {
    SetupName,
    SetupPronouns,
    SetupApiKey,
    ApiMode,
    Model,
    ApiKey,
    TokenLimit,
    Endpoint,
    Preset,
    GeminiKey,
    GroqKey,
    UserName,
    Pronouns,
    Language,
}

impl InputField {
    fn prompt(self) -> &'static str {
        match self {
            InputField::SetupName => "What's your name?: ",
            InputField::SetupPronouns => "What are your pronouns? (e.g. he/him): ",
            InputField::SetupApiKey => "Enter your OpenRouter API key: ",
            InputField::ApiMode => "Enter your API (OpenRouter/OpenAI/Custom): ",
            InputField::Model => "Enter model: ",
            InputField::ApiKey => "Enter API key: ",
            InputField::TokenLimit => "Enter Token Limit (0 for infinite): ",
            InputField::Endpoint => "Enter endpoint URL: ",
            InputField::Preset => "Enter new behaviour preset: ",
            InputField::GeminiKey => "Enter Gemini API key (empty to remove): ",
            InputField::GroqKey => "Enter Groq API key (empty to remove): ",
            InputField::UserName => "Enter your name: ",
            InputField::Pronouns => "Enter your pronouns: ",
            InputField::Language => "Enter your language (does not affect UI): ",
        }
    }

    fn initial_value(self, cfg: &Config) -> String {
        match self {
            InputField::SetupName | InputField::SetupPronouns | InputField::ApiMode => {
                String::new()
            }
            InputField::SetupApiKey | InputField::ApiKey => cfg.api_key.clone(),
            InputField::Model => cfg.model.clone(),
            InputField::TokenLimit => cfg.max_tokens.to_string(),
            InputField::Endpoint => cfg.custom_endpoint.clone(),
            InputField::Preset => cfg.behaviour_preset.clone(),
            InputField::GeminiKey => cfg.gemini_key.clone(),
            InputField::GroqKey => cfg.groq_key.clone(),
            InputField::UserName => cfg.user_name.clone(),
            InputField::Pronouns => cfg.pronouns.clone(),
            InputField::Language => cfg.language.clone(),
        }
    }
}

/// An active "edit a setting" prompt.
#[derive(Debug, Clone)]
pub struct TextInput {
    pub field: InputField,
    pub buffer: TextBuffer,
    /// Phase to return to when the prompt closes.
    restore_phase: Phase,
}

/// A new, empty buffer. No length limit: long text scrolls in the textbox.
pub fn new_buffer() -> TextBuffer {
    TextBuffer::default()
}

/// The text field currently being edited, for drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditField {
    /// Label shown before the text (e.g. "You: ").
    pub prefix: &'static str,
    pub view: EditView,
}

impl Controller {
    /// The field shown in the textbox, if one is open (even while a popup covers it).
    pub fn edit_field(&self) -> Option<EditField> {
        let (prefix, buffer) = match &self.text_input {
            Some(input) => (input.field.prompt(), &input.buffer),
            None if self.menu == Menu::Main && self.phase == Phase::AwaitingInput => {
                ("You: ", &self.chat_input)
            }
            None => return None,
        };
        Some(EditField {
            prefix,
            view: buffer.view(),
        })
    }

    /// Whether key presses currently go to a text field.
    pub fn is_editing(&self) -> bool {
        self.popup.is_none() && self.edit_field().is_some()
    }

    /// The buffer that currently receives typing, if any.
    fn active_buffer(&mut self) -> Option<&mut TextBuffer> {
        if self.popup.is_some() {
            return None;
        }
        if let Some(input) = &mut self.text_input {
            return Some(&mut input.buffer);
        }
        (self.menu == Menu::Main && self.phase == Phase::AwaitingInput)
            .then_some(&mut self.chat_input)
    }

    /// Applies an editing command (typing, deleting, caret movement, undo...).
    pub fn edit(&mut self, command: EditCommand) {
        if let Some(buffer) = self.active_buffer() {
            buffer.apply(command);
        }
    }

    /// Shows (or with empty text, clears) an input method's in-progress composition.
    pub fn set_composition(&mut self, text: &str, caret: Option<usize>) {
        if let Some(buffer) = self.active_buffer() {
            buffer.set_composition(text, caret);
        }
    }

    /// Enter: submits the open field.
    pub fn submit_input(&mut self) {
        if self.popup.is_some() {
            return;
        }
        if self.text_input.is_some() {
            self.finish_text_input(true);
        } else if self.menu == Menu::Main && self.phase == Phase::AwaitingInput {
            let message = self.chat_input.take();
            self.begin_think(crate::ai::Interaction::CustomMessage(message));
        }
    }

    /// Escape: closes a settings prompt without saving.
    pub fn cancel_input(&mut self) {
        if self.popup.is_none() && self.text_input.is_some() {
            self.finish_text_input(false);
        }
    }

    pub fn paste_input(&mut self) {
        if let Some(text) = services::clipboard_text() {
            self.edit(EditCommand::Insert(text));
        }
    }

    /// Copies the selection. With `whole_if_none` (the Copy button), copies everything
    /// when nothing is selected.
    pub fn copy_input(&mut self, whole_if_none: bool) {
        if let Some(buffer) = self.active_buffer() {
            let text = match buffer.selected_text() {
                Some(selected) => selected.to_string(),
                None if whole_if_none => buffer.text().to_string(),
                None => return,
            };
            services::set_clipboard_text(&text);
        }
    }

    pub fn cut_input(&mut self) {
        if let Some(text) = self.active_buffer().and_then(TextBuffer::cut) {
            services::set_clipboard_text(&text);
        }
    }

    /// Opens a prompt for editing `field`.
    pub(super) fn begin_text_input(&mut self, field: InputField) {
        let value = field.initial_value(&self.config);
        self.begin_text_input_with(field, &value);
    }

    /// Opens a prompt for editing `field`, starting with `value`.
    pub(super) fn begin_text_input_with(&mut self, field: InputField, value: &str) {
        if self.text_input.is_some() {
            self.finish_text_input(false);
        }
        let mut buffer = new_buffer();
        buffer.set_text(value);
        self.text_input = Some(TextInput {
            field,
            buffer,
            restore_phase: self.phase,
        });
        self.phase = Phase::AwaitingSettingsInput;
    }

    pub(super) fn finish_text_input(&mut self, submitted: bool) {
        let Some(input) = self.text_input.take() else {
            return;
        };
        self.phase = input.restore_phase;
        self.apply_text_input(input.field, submitted, input.buffer.text().to_string());
    }

    fn apply_text_input(&mut self, field: InputField, submitted: bool, value: String) {
        use InputField as F;
        match field {
            F::SetupApiKey if submitted && !value.trim().is_empty() => {
                // Checked before setup carries on; see api_check.rs.
                self.start_api_check(CheckTarget::SetupKey, value.trim().to_string());
            }
            F::SetupName | F::SetupPronouns | F::SetupApiKey => {
                if submitted && !value.is_empty() && field != F::SetupApiKey {
                    match field {
                        F::SetupName => self.config.user_name = value,
                        _ => self.config.pronouns = value,
                    }
                    self.setup_step += 1;
                } else {
                    self.show_message(match field {
                        F::SetupName => "Please enter a valid name.",
                        F::SetupPronouns => "Please enter valid pronouns.",
                        _ => "Please enter a valid API key.",
                    });
                }
                self.show_setup_step();
            }

            F::Model | F::ApiKey if submitted => {
                self.open_settings(SettingsPage::Api);
                self.submit_api_setting(field, value);
            }
            F::ApiMode | F::Model | F::ApiKey | F::TokenLimit | F::Endpoint => {
                if submitted {
                    self.apply_api_setting(field, value);
                }
                self.open_settings(SettingsPage::Api);
            }

            F::Preset => {
                if submitted {
                    self.request_preset_change(value);
                }
                self.open_settings(SettingsPage::Character);
            }

            F::GeminiKey | F::GroqKey => {
                self.open_settings(SettingsPage::BackupKeys);
                let target = match field {
                    F::GroqKey => CheckTarget::GroqKey,
                    _ => CheckTarget::GeminiKey,
                };
                let key = value.trim().to_string();
                if submitted && key != field.initial_value(&self.config) {
                    if key.is_empty() {
                        self.set_extra_key(target, key);
                    } else {
                        self.start_api_check(target, key);
                    }
                }
            }

            F::UserName | F::Pronouns | F::Language => {
                if submitted {
                    match field {
                        F::UserName => self.config.user_name = value,
                        F::Pronouns => self.config.pronouns = value,
                        _ => self.config.language = value,
                    }
                    self.save_config();
                }
                self.open_settings(SettingsPage::User);
            }
        }
    }

    fn apply_api_setting(&mut self, field: InputField, value: String) {
        match field {
            InputField::ApiMode => match ApiProvider::parse(&value) {
                Some(api) => {
                    self.config.api = api;
                    self.config.quiet_mode |= !self.config.uses_free_model();
                    if api == ApiProvider::Custom && self.config.custom_endpoint.trim().is_empty() {
                        self.show_message(
                            "Your custom endpoint is empty. It must be set for custom mode to work.",
                        );
                    }
                }
                None => self
                    .show_message("Invalid API mode. Supported: 'OpenAI', 'OpenRouter', 'Custom'."),
            },
            InputField::Endpoint => self.config.custom_endpoint = value.trim().to_string(),
            InputField::TokenLimit => match value.trim().parse::<i64>() {
                Err(_) => self
                    .show_message("Invalid input. Please enter a valid integer for token limit."),
                Ok(n) if n < 0 => {
                    self.show_message("Please enter a positive integer for token limit.")
                }
                Ok(n) => {
                    if n != 0 && n < 500 {
                        self.show_message(
                            "Warning: Setting a very low token limit (<500) may cause bugs, \
                             it is not recommended.",
                        );
                    }
                    self.config.max_tokens = n.min(u32::MAX.into()) as u32;
                }
            },
            _ => unreachable!("not an API field"),
        }
        self.save_config();
    }

    fn request_preset_change(&mut self, preset: String) {
        let character = self.config.character;
        if character.supports_preset(&preset) {
            self.show_popup(
                "Warning: Changing the preset will reset all progress. Continue?",
                &["Yes", "No"],
                super::PopupKind::ConfirmPreset(preset),
            );
        } else {
            let supported: Vec<String> = character
                .presets()
                .iter()
                .map(|p| format!("'{p}'"))
                .collect();
            self.show_message(&format!(
                "Invalid behaviour preset. Supported: {}",
                supported.join(", ")
            ));
        }
    }
}
