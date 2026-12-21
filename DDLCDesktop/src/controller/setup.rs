//! First-run setup, the disclaimer and the background update check.

use super::input::InputField;
use super::scene::Look;
use super::{Controller, Menu, PopupKind, ShellCommand};
use crate::character::Character;
use crate::services;
use crate::services::updater::CheckResult;
use crate::story;

const API_KEY_SITE: &str = "https://www.openrouter.ai";

impl Controller {
    /// Shows the current step of the first-run setup.
    pub(super) fn show_setup_step(&mut self) {
        self.dialogue.set_speed(30.0);
        self.menu = Menu::Setup;

        match self.setup_step {
            0 => {
                self.stage.place_center_large();
                let mut script = Vec::new();
                if !self.config.disclaimer_shown {
                    script.extend(story::disclaimer());
                }
                script.extend(story::firstrun_part1());
                self.play_script(script);
            }
            1 => self.begin_text_input(InputField::SetupName),
            2 => self.begin_text_input(InputField::SetupPronouns),
            3 => {
                let name = self.config.user_name.clone();
                self.play_script(story::firstrun_part2(&name));
            }
            4 => {
                let center = self.stage.area.left + self.stage.area.width / 8 * 6;
                self.stage.place_bottom(center, 750);
                if let Err(e) = services::open_url(API_KEY_SITE) {
                    log::warn!("Failed to open browser: {e}");
                    self.show_message(
                        "Failed to open web browser. Please visit https://www.openrouter.ai manually.",
                    );
                }
                self.setup_step += 1;
                self.show_setup_step();
            }
            5 => self.play_script(story::firstrun_part3()),
            6 => self.begin_text_input(InputField::SetupApiKey),
            7 => {
                self.stage.place_center_large();
                self.play_script(story::firstrun_part4());
            }
            _ => {
                self.in_setup = false;
                // it was the start of the setup
                self.config.disclaimer_shown = true;
                self.save_config();
                self.reset_fully(true);
            }
        }
    }

    /// The "Skip setup" button, for users who already know how to configure the app.
    pub(super) fn offer_skip_setup(&mut self) {
        self.show_popup(
            "You'll have to configure the app yourself. Skip setup?",
            &["Yes", "No"],
            PopupKind::SkipSetup,
        );
    }

    /// Ends the first-run setup early. What was entered so far is kept.
    pub(super) fn skip_setup(&mut self) {
        self.api_check = None;
        self.text_input = None;
        self.in_setup = false;
        // The disclaimer opens the first step's script. If it was skipped too, it's shown
        // on its own next.
        let disclaimer_lines = if self.setup_step == 0 && !self.config.disclaimer_shown {
            story::disclaimer().len()
        } else {
            0
        };
        if self.setup_step > 0 || self.line_index >= disclaimer_lines {
            self.config.disclaimer_shown = true;
        }
        self.save_config();
        self.reset_fully(true);
    }

    /// Shows the disclaimer on its own, for installs set up before it existed.
    pub(super) fn show_disclaimer(&mut self) {
        self.in_disclaimer = true;
        self.menu = Menu::Setup;
        self.dialogue.set_speed(30.0);
        self.look = Look::new(Character::Monika);
        self.stage.place_center_large();
        self.play_script(story::disclaimer());
    }

    /// The disclaimer has been read: remember that and start as normal.
    pub(super) fn finish_disclaimer(&mut self) {
        self.in_disclaimer = false;
        self.config.disclaimer_shown = true;
        self.save_config();
        self.reset();
    }

    /// Starts checking for updates in the background. `manual` checks (from settings)
    /// also say when there is nothing new.
    pub(super) fn start_update_check(&mut self, manual: bool) {
        self.update_check_manual = manual;
        self.update_check = Some(
            self.services
                .updater
                .check_async(self.services.waker.clone(), self.config.include_prereleases),
        );
    }

    /// The "Check now" button.
    pub(super) fn check_for_updates_now(&mut self) {
        if self.update_check.is_none() {
            self.start_update_check(true);
        }
    }

    /// Shows the result of the background update check once it's in. Waits while another
    /// popup is open, so it never replaces one the user hasn't answered.
    pub(super) fn poll_update_check(&mut self) {
        if self.popup.is_some() {
            return;
        }
        let Some(result) = self.update_check.as_ref().and_then(|c| c.poll()) else {
            return;
        };
        self.update_check = None;

        match result {
            CheckResult::UpToDate => {
                if self.update_check_manual {
                    self.show_message(&format!(
                        "DDLC Desktop is up to date (version {}).",
                        crate::VERSION
                    ));
                }
            }
            // Nothing anyone can do about it, and the next start checks again. Only a check
            // asked for in settings gets an answer.
            CheckResult::RateLimited => {
                if self.update_check_manual {
                    self.show_message(
                        "GitHub is getting too many update checks right now. Try again later.",
                    );
                }
            }
            CheckResult::Available => self.show_popup(
                "A new update is available! Download it now?",
                &["Yes", "No"],
                PopupKind::ConfirmUpdate,
            ),
            CheckResult::Failed(reason) => self.show_popup(
                &format!("Couldn't check for updates: {reason}"),
                &["Retry", "Ignore"],
                PopupKind::UpdateFailed,
            ),
        }
    }

    pub(super) fn confirm_update(&mut self, accepted: bool) {
        if accepted {
            match self
                .services
                .updater
                .launch_upgrade(self.config.include_prereleases)
            {
                Ok(()) => self.commands.push(ShellCommand::Quit),
                Err(e) => {
                    log::error!("Failed to launch the updater: {e}");
                    self.show_message("Failed to start the updater. Please try again later.");
                }
            }
        }
    }
}
