//! First-run setup and the "update available" flow.

use super::input::InputField;
use super::{Controller, Interaction, Menu, Phase, ShellCommand};
use crate::services;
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
                self.play_script(story::firstrun_part1());
            }
            1 => self.begin_text_input(InputField::SetupName),
            2 => self.begin_text_input(InputField::SetupPronouns),
            3 => {
                let name = self.config.user_name.clone();
                self.play_script(story::firstrun_part2(&name));
            }
            4 => {
                let center = self.stage.display_width / 8 * 6;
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
                self.save_config();
                self.reset_fully(true);
            }
        }
    }

    pub(super) fn poll_update_check(&mut self) {
        let Some(available) = self.update_check.as_ref().and_then(|c| c.poll()) else {
            return;
        };
        self.update_check = None;

        if available {
            self.in_update = true;
            self.menu = Menu::Update;
            self.dialogue.set_speed(50.0);
            let name = self.config.user_name.clone();
            self.play_script(story::update_available(&name));
        } else {
            self.begin_think(Interaction::WindowOpen);
        }
    }

    pub(super) fn confirm_update(&mut self, accepted: bool) {
        if accepted {
            match self.services.updater.launch_upgrade() {
                Ok(()) => self.commands.push(ShellCommand::Quit),
                Err(e) => {
                    log::error!("Failed to launch the updater: {e}");
                    self.show_message("Failed to start the updater. Please try again later.");
                    self.decline_update();
                }
            }
        } else {
            self.decline_update();
        }
    }

    fn decline_update(&mut self) {
        self.in_update = false;
        self.phase = Phase::Idle;
        self.show_main_menu();
        self.click();
    }
}
