//! Checking an API key or model before it is saved, in the first-run setup and in the API
//! settings. Without this a bad key or a model that can't talk to the app is only found
//! out on the next conversation, as an error story.

use super::input::InputField;
use super::menu::SettingsPage;
use super::{Controller, Menu, PopupKind};
use crate::ai::{CheckOutcome, Endpoint, Interaction, PendingCheck, RequestContext};
use crate::config::ApiProvider;
use crate::history::ChatEntry;

/// What is being checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckTarget {
    /// The API key asked for during the first-run setup.
    SetupKey,
    Key,
    Model,
    /// The Gemini key.
    GeminiKey,
    GroqKey,
}

impl CheckTarget {
    fn field(self) -> InputField {
        match self {
            CheckTarget::SetupKey => InputField::SetupApiKey,
            CheckTarget::Key => InputField::ApiKey,
            CheckTarget::Model => InputField::Model,
            CheckTarget::GeminiKey => InputField::GeminiKey,
            CheckTarget::GroqKey => InputField::GroqKey,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            CheckTarget::SetupKey | CheckTarget::Key => "API key",
            CheckTarget::Model => "model",
            CheckTarget::GeminiKey => "Gemini key",
            CheckTarget::GroqKey => "Groq key",
        }
    }
}

/// A check in progress. The value is saved only once it passes (or the user says so).
pub(super) struct ApiCheck {
    target: CheckTarget,
    value: String,
    pending: PendingCheck,
}

/// The popup shown when a check doesn't pass. `unknown`: the check itself failed, so the
/// value may still be fine and can be saved anyway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCheck {
    pub(super) target: CheckTarget,
    pub(super) value: String,
    pub(super) unknown: bool,
}

impl Controller {
    pub(super) fn is_checking_api(&self) -> bool {
        self.api_check.is_some()
    }

    /// Starts checking `value` for `target` in the background.
    pub(super) fn start_api_check(&mut self, target: CheckTarget, value: String) {
        let mut config = self.config.clone();
        let pending = match target {
            CheckTarget::SetupKey | CheckTarget::Key => {
                config.api_key = value.clone();
                self.services
                    .ai
                    .check_key(config.api, Endpoint::from_config(&config))
            }
            CheckTarget::GeminiKey => {
                config.gemini_key = value.clone();
                self.services
                    .ai
                    .check_key(ApiProvider::Custom, Endpoint::gemini(&config))
            }
            CheckTarget::GroqKey => {
                config.groq_key = value.clone();
                self.services
                    .ai
                    .check_key(ApiProvider::Custom, Endpoint::groq(&config))
            }
            CheckTarget::Model => {
                // The first message of a conversation, as the app would really send it.
                config.model = value.clone();
                let character = config.character;
                let opened =
                    Interaction::WindowOpen.describe(config.display_user_name(), character);
                let payload = RequestContext::from_config(&config)
                    .build_payload(&[], &ChatEntry::user_action(opened));
                self.services.ai.check_model(
                    config.api,
                    Endpoint::from_config(&config),
                    payload,
                    character,
                )
            }
        };
        self.api_check = Some(ApiCheck {
            target,
            value,
            pending,
        });
        self.display_think_after(&format!("Checking the {}", target.noun()));
    }

    /// Looks up OpenRouter's daily count of free requests, for the API settings page.
    pub(super) fn ask_free_quota(&mut self) {
        if self.config.api == ApiProvider::OpenRouter && !self.config.api_key.is_empty() {
            let endpoint = Endpoint::from_config(&self.config);
            self.pending_quota = Some(self.services.ai.free_quota(endpoint));
        }
    }

    pub(super) fn poll_free_quota(&mut self) {
        let Some(quota) = self.pending_quota.as_ref().and_then(|p| p.poll()) else {
            return;
        };
        self.pending_quota = None;
        let changed = quota.is_some() && quota != self.free_quota;
        if let (Some((used, limit)), true) = (quota, changed) {
            log::info!("OpenRouter free requests used today: {used} of {limit}");
            self.free_quota = quota;
            if self.menu == Menu::Settings(SettingsPage::Api) && !self.is_checking_api() {
                self.dialogue.say(&self.api_page_text());
            }
        }
    }

    /// Handles the result of the check once it's in.
    pub(super) fn poll_api_check(&mut self) {
        if self.popup.is_some() {
            return;
        }
        let Some(outcome) = self.api_check.as_ref().and_then(|c| c.pending.poll()) else {
            return;
        };
        let Some(check) = self.api_check.take() else {
            return;
        };
        let (reason, unknown) = match outcome {
            CheckOutcome::Valid => {
                log::info!("The {} passed its check", check.target.noun());
                self.save_checked(check.target, check.value, true);
                return;
            }
            CheckOutcome::Invalid(reason) => (reason, false),
            CheckOutcome::Unknown(reason) => (
                format!("Couldn't check the {}: {reason}", check.target.noun()),
                true,
            ),
        };
        log::warn!("The {} check failed: {reason}", check.target.noun());

        self.restore_after_check(check.target);
        let setup = check.target == CheckTarget::SetupKey;
        let options: &[&str] = match (unknown, setup) {
            (false, true) => &["Try again"],
            (false, false) => &["Try again", "Cancel"],
            (true, true) => &["Try again", "Use anyway"],
            (true, false) => &["Try again", "Save anyway", "Cancel"],
        };
        self.show_popup(
            &reason,
            options,
            PopupKind::CheckFailed(FailedCheck {
                target: check.target,
                value: check.value,
                unknown,
            }),
        );
    }

    /// The user answered the popup for a check that didn't pass.
    pub(super) fn answer_failed_check(&mut self, failed: FailedCheck, index: usize) {
        // The user may have gone back to the conversation meanwhile, which can't carry on
        // behind a prompt.
        match failed.target {
            CheckTarget::SetupKey => {}
            CheckTarget::Key | CheckTarget::Model => self.open_settings(SettingsPage::Api),
            CheckTarget::GeminiKey | CheckTarget::GroqKey => {
                self.open_settings(SettingsPage::BackupKeys);
            }
        }
        match index {
            0 => self.begin_text_input_with(failed.target.field(), &failed.value),
            1 if failed.unknown => self.save_checked(failed.target, failed.value, false),
            // Cancel: the old value stays.
            _ => {}
        }
    }

    /// Takes the new key or model into use. `checked`: it passed the check.
    fn save_checked(&mut self, target: CheckTarget, value: String, checked: bool) {
        match target {
            CheckTarget::SetupKey => {
                self.config.api_key = value;
                self.setup_step += 1;
                self.show_setup_step();
                return;
            }
            CheckTarget::Key => self.config.api_key = value,
            CheckTarget::Model => {
                self.config.model = value;
                self.config.quiet_mode |= !self.config.uses_free_model();
            }
            CheckTarget::GeminiKey | CheckTarget::GroqKey => {
                self.restore_after_check(target);
                self.set_extra_key(target, value);
                return;
            }
        }
        self.save_config();
        self.restore_after_check(target);
        if checked {
            self.show_message(&format!("The {} works and has been saved.", target.noun()));
        }
    }

    /// Replaces the "Checking..." text with what was shown before.
    fn restore_after_check(&mut self, target: CheckTarget) {
        if target == CheckTarget::SetupKey {
            self.dialogue.say("");
        } else if self.menu == Menu::Settings(SettingsPage::Api) {
            self.open_settings(SettingsPage::Api);
        } else if self.menu == Menu::Settings(SettingsPage::BackupKeys) {
            self.open_settings(SettingsPage::BackupKeys);
        }
    }

    /// Takes a Gemini or Groq key into use (empty: stops using one).
    pub(super) fn set_extra_key(&mut self, target: CheckTarget, key: String) {
        let store = &self.services.config_store;
        let groq = target == CheckTarget::GroqKey;
        let saved = if groq { store.save_groq_key(&key) } else { store.save_gemini_key(&key) };
        let noun = target.noun();
        if let Err(e) = saved {
            log::warn!("Couldn't save the {noun}: {e:#}");
            self.show_message(&format!("The {noun} couldn't be saved."));
            return;
        }
        let message = if key.is_empty() {
            format!("The {noun} was removed.")
        } else {
            format!("The {noun} was saved. It answers when the free models can't.")
        };
        *(if groq { &mut self.config.groq_key } else { &mut self.config.gemini_key }) = key;
        self.open_settings(SettingsPage::BackupKeys);
        self.show_message(&message);
    }

    /// A new key or model was entered in the API settings: check it before saving.
    pub(super) fn submit_api_setting(&mut self, field: InputField, value: String) {
        let value = value.trim().to_string();
        let target = if field == InputField::Model {
            CheckTarget::Model
        } else {
            CheckTarget::Key
        };
        if value.is_empty() {
            // Local servers often need no key at all.
            if target == CheckTarget::Key && self.config.api == ApiProvider::Custom {
                self.save_checked(target, value, false);
            } else {
                self.show_message(&format!("Please enter a valid {}.", target.noun()));
            }
            return;
        }
        self.start_api_check(target, value);
    }
}
