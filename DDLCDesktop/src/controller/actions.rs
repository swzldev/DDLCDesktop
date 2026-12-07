//! What each textbox button does.

use super::Controller;
use super::menu::ButtonAction;
use crate::character::Character;
use crate::config::{InputMode, MAX_AUTO_SPEED, MIN_AUTO_SPEED};
use crate::services::autostart;
use crate::text_edit::EditCommand;

impl Controller {
    /// Dispatches a pressed (enabled) button.
    pub fn press(&mut self, action: ButtonAction) {
        use ButtonAction as A;
        match action {
            A::Close => self.close(),
            A::Quit => self.close(),
            A::ToggleAuto => self.auto_mode = !self.auto_mode,
            A::Reset => self.reset_fully(false),
            A::ToggleInputMode => self.toggle_input_mode(),
            A::Open(page) => self.open_settings(page),
            A::BackToMain => self.show_main_menu(),

            A::ToggleRunInBackground => {
                self.config.run_in_background = !self.config.run_in_background;
                if self.config.run_in_background {
                    self.show_message(
                        "Closing will now minimise the app. It can be reshown via the system tray.",
                    );
                }
                self.save_config();
            }
            A::ToggleRunOnBoot => self.toggle_run_on_boot(),
            A::CycleAutoSpeed => {
                let next = self.config.auto_mode_speed + 1;
                self.config.auto_mode_speed = if next > MAX_AUTO_SPEED {
                    MIN_AUTO_SPEED
                } else {
                    next
                };
                self.save_config();
            }
            A::ToggleRichPresence => {
                self.config.rpc_enable = !self.config.rpc_enable;
                self.update_presence(self.config.rpc_enable);
                self.save_config();
            }
            A::ToggleRichPresenceCharacter => {
                self.config.rpc_display_current_character =
                    !self.config.rpc_display_current_character;
                self.update_presence(false);
                self.save_config();
            }
            A::ToggleWindowControl => {
                self.config.enable_window_controls = !self.config.enable_window_controls;
                self.save_config();
            }
            A::ToggleCheckUpdatesOnStart => {
                self.config.check_updates_on_start = !self.config.check_updates_on_start;
                self.save_config();
            }
            A::TogglePrereleases => {
                self.config.include_prereleases = !self.config.include_prereleases;
                self.save_config();
            }
            A::CheckForUpdatesNow => self.check_for_updates_now(),
            A::OpenReleaseNotes => {
                let url = crate::services::updater::RELEASES_URL;
                if let Err(e) = crate::services::open_url(url) {
                    log::warn!("Failed to open browser: {e}");
                    self.show_message(&format!(
                        "Failed to open web browser. Please visit {url} manually."
                    ));
                }
            }
            A::SwitchCharacter(character) => self.switch_character(character),
            A::Edit(field) => self.begin_text_input(field),

            A::InputSubmit => self.finish_text_input(true),
            A::InputCancel => self.finish_text_input(false),
            A::InputClear => self.edit(EditCommand::Clear),
            A::InputCopy => self.copy_input(true),
            A::InputPaste => self.paste_input(),
        }
    }

    fn toggle_input_mode(&mut self) {
        match self.config.input_mode {
            InputMode::Text => {
                self.config.input_mode = InputMode::Choice;
                self.await_choice(true);
            }
            InputMode::Choice => {
                self.config.input_mode = InputMode::Text;
                self.await_input();
            }
        }
        self.save_config();
    }

    fn toggle_run_on_boot(&mut self) {
        let enable = !self.config.run_on_boot;
        match autostart::set_enabled(enable) {
            Ok(()) => {
                self.config.run_on_boot = enable;
                if enable {
                    self.show_message(
                        "Run on boot enabled, the application will now open at startup.",
                    );
                }
                self.save_config();
            }
            Err(e) => {
                log::error!("Failed to change run on boot: {e}");
                self.show_message(if enable {
                    "Failed to enable run on boot. Please try again."
                } else {
                    "Failed to disable run on boot. Please try again."
                });
            }
        }
    }

    fn switch_character(&mut self, character: Character) {
        if character == self.config.character {
            self.show_message("You cannot change to the same character.");
            return;
        }
        self.set_character(character, true);
        self.save_config();
        self.reset();
    }
}
