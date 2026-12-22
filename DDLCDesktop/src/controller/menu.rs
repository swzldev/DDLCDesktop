//! Menus and the textbox buttons.
//!
//! Instead of building widget objects with closures and raw pointers into the config (the
//! original approach), buttons are *derived* from state every frame: [`Controller::buttons`]
//! returns plain data whose labels and enabled flags always reflect the current state, and
//! pressing one yields a [`ButtonAction`] that the controller dispatches.

use super::Controller;
use super::input::InputField;
use crate::character::Character;
use crate::config::ApiProvider;
use crate::config::{InputMode, MAX_SOUND_VOLUME};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Main,
    Settings(SettingsPage),
    Setup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    Root,
    Application,
    /// UI sounds and music settings.
    Audio,
    /// Music controls, opened from the main menu.
    Music,
    Discord,
    Api,
    Character,
    CharacterSwitch,
    /// Keys of services that answer when OpenRouter's free models can't.
    BackupKeys,
    User,
    Updates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonAction {
    // main menu
    Close,
    ToggleAuto,
    Reset,
    ToggleInputMode,
    // navigation
    Open(SettingsPage),
    BackToMain,
    // settings
    ToggleRunInBackground,
    ToggleRunOnBoot,
    CycleAutoSpeed,
    ToggleUiSounds,
    SoundVolumeDown,
    SoundVolumeUp,
    // music (the Music page, the music settings and setup)
    ToggleMusic,
    MusicVolumeDown,
    MusicVolumeUp,
    ToggleShuffle,
    MusicPlayPause,
    MusicNext,
    MusicPrevious,
    ToggleRichPresence,
    ToggleRichPresenceCharacter,
    ToggleWindowControl,
    StartPoem,
    ForgetMemories,
    /// No first messages or visitors.
    ToggleQuiet,
    ToggleCheckUpdatesOnStart,
    TogglePrereleases,
    CheckForUpdatesNow,
    OpenReleaseNotes,
    OpenDiscord,
    OpenModelList,
    SwitchCharacter(Character),
    Edit(InputField),
    // setup
    SkipSetup,
    Quit,
    // text input
    InputSubmit,
    InputClear,
    InputCopy,
    InputPaste,
    InputCancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonSpec {
    pub label: String,
    pub enabled: bool,
    pub action: ButtonAction,
}

fn button(label: impl Into<String>, action: ButtonAction) -> ButtonSpec {
    ButtonSpec {
        label: label.into(),
        enabled: true,
        action,
    }
}

fn toggle(label: &str, on: bool, action: ButtonAction) -> ButtonSpec {
    button(format!("{label}{}", if on { "ON" } else { "OFF" }), action)
}

pub const AUTO_SPEED_LABELS: [&str; 5] = ["Very slow", "Slow", "Normal", "Fast", "Very fast"];

impl Controller {
    /// The buttons currently shown along the textbox.
    pub fn buttons(&self) -> Vec<ButtonSpec> {
        use ButtonAction as A;
        use SettingsPage as P;

        let cfg = &self.config;
        if self.text_input.is_some() {
            let mut buttons = vec![
                button("Submit", A::InputSubmit),
                button("Clear", A::InputClear),
                button("Copy", A::InputCopy),
                button("Paste", A::InputPaste),
                button("Cancel", A::InputCancel),
            ];
            if self.in_setup {
                buttons.push(toggle("Music: ", cfg.music_enabled, A::ToggleMusic));
                buttons.push(button("Skip setup", A::SkipSetup));
            }
            if self.text_input.as_ref().map(|input| input.field) == Some(InputField::Model) {
                buttons.push(button("OpenRouter model list", A::OpenModelList));
            }
            return buttons;
        }

        let back = |page| button("Back", A::Open(page));

        match self.menu {
            Menu::Main => {
                let mut input_mode = button(
                    format!(
                        "Input Mode: {}",
                        match cfg.input_mode {
                            InputMode::Choice => "Choice",
                            InputMode::Text => "Text",
                        }
                    ),
                    A::ToggleInputMode,
                );
                input_mode.enabled = self.input_mode_switchable;
                let mut buttons = vec![
                    button("Close", A::Close),
                    toggle("Auto: ", self.auto_mode, A::ToggleAuto),
                    button("Reset", A::Reset),
                    toggle("Quiet: ", cfg.quiet_mode, A::ToggleQuiet),
                    input_mode,
                    button("Music", A::Open(P::Music)),
                    button("Settings", A::Open(P::Root)),
                ];
                let mut poem = button("Poem", A::StartPoem);
                poem.enabled = self.can_start_turn();
                buttons.insert(3, poem);
                buttons
            }
            Menu::Settings(P::Root) => vec![
                button("Application", A::Open(P::Application)),
                button("Audio", A::Open(P::Audio)),
                button("Discord RPC", A::Open(P::Discord)),
                button("API", A::Open(P::Api)),
                button("Character", A::Open(P::Character)),
                button("User", A::Open(P::User)),
                button("Updates", A::Open(P::Updates)),
                button("Discord", A::OpenDiscord),
                button("Back", A::BackToMain),
            ],
            Menu::Settings(P::Application) => vec![
                toggle(
                    "Run in background: ",
                    cfg.run_in_background,
                    A::ToggleRunInBackground,
                ),
                toggle("Run on boot: ", cfg.run_on_boot, A::ToggleRunOnBoot),
                button(
                    format!(
                        "Auto Speed: {}",
                        AUTO_SPEED_LABELS[(cfg.auto_mode_speed - 1).clamp(0, 4) as usize]
                    ),
                    A::CycleAutoSpeed,
                ),
                back(P::Root),
            ],
            Menu::Settings(P::Audio) => {
                let mut sounds_down = button("SFX -", A::SoundVolumeDown);
                sounds_down.enabled = cfg.ui_sounds && cfg.sound_volume > 0;
                let mut sounds_up = button("SFX +", A::SoundVolumeUp);
                sounds_up.enabled = cfg.ui_sounds && cfg.sound_volume < MAX_SOUND_VOLUME;
                let [music_down, music_up] = self.music_volume_buttons("Music -", "Music +");
                vec![
                    toggle("SFX: ", cfg.ui_sounds, A::ToggleUiSounds),
                    sounds_down,
                    sounds_up,
                    toggle("Music: ", cfg.music_enabled, A::ToggleMusic),
                    music_down,
                    music_up,
                    toggle("Shuffle: ", cfg.music_shuffle, A::ToggleShuffle),
                    back(P::Root),
                ]
            }
            Menu::Settings(P::Music) => {
                let on = cfg.music_enabled && self.services.music.status().is_some();
                let mut play_pause = button(
                    if self.is_music_playing() {
                        "Pause"
                    } else {
                        "Play"
                    },
                    A::MusicPlayPause,
                );
                let mut previous = button("Previous", A::MusicPrevious);
                let mut next = button("Next", A::MusicNext);
                for b in [&mut play_pause, &mut previous, &mut next] {
                    b.enabled = on;
                }
                let [down, up] = self.music_volume_buttons("Volume -", "Volume +");
                vec![
                    play_pause,
                    previous,
                    next,
                    toggle("Shuffle: ", cfg.music_shuffle, A::ToggleShuffle),
                    toggle("Music: ", cfg.music_enabled, A::ToggleMusic),
                    down,
                    up,
                    button("Back", A::BackToMain),
                ]
            }
            Menu::Settings(P::Discord) => {
                let mut show_character = toggle(
                    "Display character: ",
                    cfg.rpc_display_current_character,
                    A::ToggleRichPresenceCharacter,
                );
                show_character.enabled = cfg.rpc_enable;
                vec![
                    toggle(
                        "Discord Rich Presence: ",
                        cfg.rpc_enable,
                        A::ToggleRichPresence,
                    ),
                    show_character,
                    back(P::Root),
                ]
            }
            Menu::Settings(P::Api) => {
                let mut buttons = vec![
                    button("API Mode", A::Edit(InputField::ApiMode)),
                    button("Model", A::Edit(InputField::Model)),
                    button("API Key", A::Edit(InputField::ApiKey)),
                    button("Token Limit", A::Edit(InputField::TokenLimit)),
                ];
                if cfg.api == crate::config::ApiProvider::Custom {
                    buttons.push(button("Endpoint", A::Edit(InputField::Endpoint)));
                }
                // Nothing to change while a new key or model is being checked.
                if self.is_checking_api() {
                    for b in &mut buttons {
                        b.enabled = false;
                    }
                }
                buttons.push(button("Backup keys", A::Open(P::BackupKeys)));
                buttons.push(back(P::Root));
                buttons
            }
            Menu::Settings(P::Character) => vec![
                button("Switch character", A::Open(P::CharacterSwitch)),
                button("Preset", A::Edit(InputField::Preset)),
                toggle(
                    "Window control: ",
                    cfg.enable_window_controls,
                    A::ToggleWindowControl,
                ),
                back(P::Root),
            ],
            Menu::Settings(P::BackupKeys) => {
                let mut buttons = vec![
                    button("Gemini key", A::Edit(InputField::GeminiKey)),
                    button("Groq key", A::Edit(InputField::GroqKey)),
                ];
                // One check at a time: another would replace the one that is running.
                for b in &mut buttons {
                    b.enabled = !self.is_checking_api();
                }
                buttons.push(back(P::Api));
                buttons
            }
            Menu::Settings(P::CharacterSwitch) => Character::ALL
                .into_iter()
                .map(|c| button(c.name(), A::SwitchCharacter(c)))
                .chain(std::iter::once(back(P::Character)))
                .collect(),
            Menu::Settings(P::User) => vec![
                button("Name", A::Edit(InputField::UserName)),
                button("Pronouns", A::Edit(InputField::Pronouns)),
                button("Language", A::Edit(InputField::Language)),
                button("Forget memories", A::ForgetMemories),
                back(P::Root),
            ],
            Menu::Settings(P::Updates) => {
                let checking = self.update_check.is_some();
                let mut check_now = button(
                    if checking { "Checking..." } else { "Check now" },
                    A::CheckForUpdatesNow,
                );
                check_now.enabled = !checking && self.services.updater.is_installed();
                vec![
                    toggle(
                        "Check on start: ",
                        cfg.check_updates_on_start,
                        A::ToggleCheckUpdatesOnStart,
                    ),
                    toggle(
                        "Pre-releases: ",
                        cfg.include_prereleases,
                        A::TogglePrereleases,
                    ),
                    check_now,
                    button("Release notes", A::OpenReleaseNotes),
                    back(P::Root),
                ]
            }
            // The disclaimer on its own (for older installs) can't be skipped.
            Menu::Setup if self.in_setup => {
                let mut skip = button("Skip setup", A::SkipSetup);
                skip.enabled = !self.is_checking_api();
                vec![
                    // Setup has no settings, so music can be turned off here.
                    toggle("Music: ", cfg.music_enabled, A::ToggleMusic),
                    skip,
                    button("Quit", A::Quit),
                ]
            }
            Menu::Setup => vec![button("Quit", A::Quit)],
        }
    }

    /// Music volume down/up buttons, disabled at the ends and while music is off.
    fn music_volume_buttons(&self, down: &str, up: &str) -> [ButtonSpec; 2] {
        let cfg = &self.config;
        let mut down = button(down, ButtonAction::MusicVolumeDown);
        down.enabled = cfg.music_enabled && cfg.music_volume > 0;
        let mut up = button(up, ButtonAction::MusicVolumeUp);
        up.enabled = cfg.music_enabled && cfg.music_volume < MAX_SOUND_VOLUME;
        [down, up]
    }

    /// Opens a settings page and shows its description in the textbox.
    pub(super) fn api_page_text(&self) -> String {
        let cfg = &self.config;
        let mut text = format!("API: {} | Model: {}\n", cfg.api.display_name(), cfg.model);
        if cfg.api == ApiProvider::Custom {
            let endpoint = if cfg.custom_endpoint.is_empty() {
                "[Not set]"
            } else {
                &cfg.custom_endpoint
            };
            // A long address takes the room of the last line.
            text.push_str(&format!("Endpoint: {endpoint}"));
            return text;
        }
        if let (ApiProvider::OpenRouter, Some((used, limit))) = (cfg.api, self.free_quota) {
            text.push_str(&format!("Free requests used today: {used} of {limit}\n"));
        }
        text.push_str("Choose an option...");
        text
    }

    pub(super) fn open_settings(&mut self, page: SettingsPage) {
        self.menu = Menu::Settings(page);
        self.dialogue.set_speed(100.0);

        let cfg = &self.config;
        let text = match page {
            SettingsPage::Root => Some("Choose an option...".to_string()),
            SettingsPage::Audio => Some(format!(
                "SFX volume: {}% | Music volume: {}%\nChoose an option...",
                cfg.sound_volume, cfg.music_volume
            )),
            SettingsPage::Music => Some(self.music_page_text()),
            SettingsPage::Api => {
                let text = self.api_page_text();
                self.ask_free_quota();
                Some(text)
            }
            SettingsPage::Character => Some(format!(
                "Current character: {}\nCurrent preset: {}\nChoose an option...",
                cfg.character, cfg.behaviour_preset
            )),
            SettingsPage::BackupKeys => Some(format!(
                "Asked when OpenRouter's free models are full. Gemini: {} | Groq: {}\nChoose an option...",
                if cfg.gemini_key.is_empty() { "not set" } else { "set" },
                if cfg.groq_key.is_empty() { "not set" } else { "set" },
            )),
            SettingsPage::CharacterSwitch => Some(format!(
                "Select a new character...\nCurrent: {}",
                cfg.character
            )),
            SettingsPage::User => Some(format!(
                "User name: {} | Language: {}\nPronouns: {} | {} remembers {} things about you\nChoose an option...",
                cfg.user_name,
                cfg.language,
                cfg.pronouns,
                cfg.character,
                self.services.memory.facts(cfg.character).len()
            )),
            SettingsPage::Updates => Some(if self.services.updater.is_installed() {
                format!("Installed version: {}\nChoose an option...", crate::VERSION)
            } else {
                format!(
                    "Installed version: {}\nThe updater (Updater.exe) is missing, so updates \
                     can't be checked. Reinstall DDLC Desktop to get it back.",
                    crate::VERSION
                )
            }),
            SettingsPage::Application | SettingsPage::Discord => None,
        };
        if let Some(text) = text {
            self.dialogue.say(&text);
        }
    }
}
