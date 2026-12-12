//! Background music: the Music page in the main menu, the music settings and the setup
//! button all change the same settings, which the player follows.

use super::{Controller, Menu, SettingsPage};
use crate::config::MAX_SOUND_VOLUME;

/// How much one press of a volume button changes the volume.
pub(super) const VOLUME_STEP: u32 = 10;

impl Controller {
    /// Sets the player up from the settings and starts the music if it is on.
    pub(super) fn start_music(&mut self) {
        let music = &mut self.services.music;
        music.set_volume(self.config.music_volume);
        music.set_shuffle(self.config.music_shuffle);
        // Carry on with the song from last time (from its start).
        music.select(&self.config.music_track);
        if self.config.music_enabled {
            music.play();
        }
    }

    /// Whether music is playing (the shell keeps waking up to move on between tracks).
    pub fn is_music_playing(&self) -> bool {
        self.services.music.is_playing()
    }

    /// Moves on to the next track when one ends.
    pub(super) fn tick_music(&mut self) {
        if self.services.music.tick() {
            self.remember_track();
            self.refresh_music_page();
        }
    }

    /// Saves which song is playing, so the next start begins with it.
    fn remember_track(&mut self) {
        let Some(file) = self.services.music.current_file() else {
            return;
        };
        if self.config.music_track != file {
            self.config.music_track = file.to_string();
            // A saved config marks setup as done; setup saves everything at its end.
            if !self.in_setup {
                self.save_config();
            }
        }
    }

    pub(super) fn toggle_music(&mut self) {
        self.config.music_enabled = !self.config.music_enabled;
        if self.config.music_enabled {
            self.services.music.play();
        } else {
            self.services.music.stop();
        }
        // A saved config marks setup as done, so during setup this is saved at its end.
        if !self.in_setup {
            self.save_config();
        }
        self.refresh_music_page();
    }

    pub(super) fn change_music_volume(&mut self, up: bool) {
        let volume = self.config.music_volume;
        self.config.music_volume = if up {
            (volume + VOLUME_STEP).min(MAX_SOUND_VOLUME)
        } else {
            volume.saturating_sub(VOLUME_STEP)
        };
        self.services.music.set_volume(self.config.music_volume);
        self.save_config();
        self.refresh_music_page();
    }

    pub(super) fn toggle_shuffle(&mut self) {
        self.config.music_shuffle = !self.config.music_shuffle;
        self.services.music.set_shuffle(self.config.music_shuffle);
        self.save_config();
    }

    pub(super) fn music_play_pause(&mut self) {
        if self.services.music.is_playing() {
            self.services.music.pause();
        } else {
            self.services.music.play();
        }
        self.refresh_music_page();
    }

    pub(super) fn music_next(&mut self) {
        self.services.music.next();
        self.remember_track();
        self.refresh_music_page();
    }

    pub(super) fn music_previous(&mut self) {
        self.services.music.previous();
        self.remember_track();
        self.refresh_music_page();
    }

    /// The text of the Music page.
    pub(super) fn music_page_text(&self) -> String {
        let cfg = &self.config;
        let playing = match self.services.music.status() {
            _ if !cfg.music_enabled => "Music is off.".to_string(),
            Some(status) => format!(
                "{}: {} ({}/{})",
                if status.paused {
                    "Paused"
                } else {
                    "Now playing"
                },
                status.track,
                status.number,
                status.count
            ),
            None => "No music found. Reinstalling DDLC Desktop should bring it back.".to_string(),
        };
        format!("{playing}\nVolume: {}%", cfg.music_volume)
    }

    /// Pages showing the music's state are redrawn when it changes.
    fn refresh_music_page(&mut self) {
        if let Menu::Settings(page @ (SettingsPage::Music | SettingsPage::Audio)) = self.menu {
            self.open_settings(page);
        }
    }
}
