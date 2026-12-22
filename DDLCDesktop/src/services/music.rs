//! Background music: DDLC's soundtrack from `assets/bgm`, played one track after another.
//!
//! Tracks are streamed from disk, one [`Player`] per track. The controller calls
//! [`MusicPlayer::tick`] regularly to move on when a track ends. Without an audio device,
//! or without the music files, everything here does nothing.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rodio::mixer::Mixer;
use rodio::{Decoder, Player};

/// The soundtrack, in play order: file in `assets/bgm` and its name on the official OST.
/// The game's glitched versions, short stingers and per-character variants are left out.
// Names are from memory of the OST; check them against it if one looks wrong. "8.ogg" is
// described in the game's code as "trouble resolved"; its OST name isn't certain.
const TRACKS: &[(&str, &str)] = &[
    ("1.ogg", "Doki Doki Literature Club!"),
    ("2.ogg", "Ohayou Sayori!"),
    ("3.ogg", "Dreams of Love and Literature"),
    ("5.ogg", "Okay, Everyone!"),
    ("6.ogg", "Play With Me"),
    ("4.ogg", "Poem Panic!"),
    ("7.ogg", "Daijoubu"),
    ("8.ogg", "Trouble Resolved"),
    ("9.ogg", "My Feelings"),
    ("10.ogg", "My Confession"),
    ("d.ogg", "Sayo-nara"),
    ("m1.ogg", "Just Monika"),
    ("monika-end.ogg", "I Still Love You"),
    ("credits.ogg", "Your Reality"),
];

/// Within this much of a track's start, "Previous" goes to the previous track; after it,
/// it starts the current one again (like most music players).
const RESTART_THRESHOLD: Duration = Duration::from_secs(3);

struct Track {
    file: &'static str,
    path: PathBuf,
    name: &'static str,
}

/// What the music is doing, for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicStatus {
    pub track: &'static str,
    /// 1-based position in the soundtrack.
    pub number: usize,
    pub count: usize,
    pub paused: bool,
}

pub struct MusicPlayer {
    mixer: Option<Mixer>,
    tracks: Vec<Track>,
    /// Index into `tracks` of the current (or next to start) track.
    current: usize,
    /// The playing track; `None` while stopped.
    player: Option<Player>,
    /// Tracks played before the current one, for "Previous" in shuffle mode.
    history: Vec<usize>,
    volume: f32,
    shuffle: bool,
    rng: u64,
}

impl MusicPlayer {
    /// Finds the soundtrack in `bgm_dir`. Plays nothing until [`MusicPlayer::play`].
    pub fn new(mixer: Option<Mixer>, bgm_dir: &Path) -> Self {
        let tracks: Vec<Track> = TRACKS
            .iter()
            .map(|(file, name)| Track {
                file,
                path: bgm_dir.join(file),
                name,
            })
            .filter(|t| t.path.is_file())
            .collect();
        if tracks.is_empty() {
            log::warn!("No music found in {}", bgm_dir.display());
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Self {
            mixer,
            tracks,
            current: 0,
            player: None,
            history: Vec::new(),
            volume: 0.5,
            shuffle: false,
            rng: seed | 1,
        }
    }

    /// File name of the current track (e.g. "2.ogg"), to remember between runs.
    pub fn current_file(&self) -> Option<&'static str> {
        self.tracks.get(self.current).map(|t| t.file)
    }

    /// Makes the track with file name `file` the current one, if it is in the soundtrack.
    /// Takes effect the next time music starts.
    pub fn select(&mut self, file: &str) {
        if let Some(index) = self.tracks.iter().position(|t| t.file == file) {
            self.current = index;
        }
    }

    pub fn is_playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| !p.is_paused())
    }

    /// The current track, if music is on (playing or paused).
    pub fn status(&self) -> Option<MusicStatus> {
        self.player.as_ref()?;
        let track = self.tracks.get(self.current)?;
        Some(MusicStatus {
            track: track.name,
            number: self.current + 1,
            count: self.tracks.len(),
            paused: !self.is_playing(),
        })
    }

    /// Starts the current track, or carries on if music is already on.
    pub fn play(&mut self) {
        match &self.player {
            Some(player) => player.play(),
            None => self.start(self.current),
        }
    }

    pub fn pause(&mut self) {
        if let Some(player) = &self.player {
            player.pause();
        }
    }

    /// Stops the music. [`MusicPlayer::play`] starts the same track from the beginning.
    pub fn stop(&mut self) {
        self.player = None;
    }

    pub fn next(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        self.history.push(self.current);
        let next = if self.shuffle {
            self.random_track()
        } else {
            (self.current + 1) % self.tracks.len()
        };
        self.start(next);
    }

    pub fn previous(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        if self
            .player
            .as_ref()
            .is_some_and(|p| p.get_pos() > RESTART_THRESHOLD)
        {
            self.start(self.current);
            return;
        }
        let previous = match self.history.pop() {
            Some(index) => index,
            None => (self.current + self.tracks.len() - 1) % self.tracks.len(),
        };
        self.start(previous);
    }

    /// Volume 0–100.
    pub fn set_volume(&mut self, volume: u32) {
        self.volume = volume.min(100) as f32 / 100.0;
        if let Some(player) = &self.player {
            player.set_volume(self.volume);
        }
    }

    pub fn set_shuffle(&mut self, shuffle: bool) {
        self.shuffle = shuffle;
    }

    /// Moves on when the current track has ended. Returns whether the track changed.
    pub fn tick(&mut self) -> bool {
        let finished = self
            .player
            .as_ref()
            .is_some_and(|p| !p.is_paused() && p.empty());
        if finished {
            self.next();
        }
        finished
    }

    /// Starts track `index` from its beginning, whether or not music was paused. One that
    /// can't be played is skipped.
    fn start(&mut self, index: usize) {
        self.player = None;
        self.current = index.min(self.tracks.len().saturating_sub(1));
        let Some(mixer) = self.mixer.clone() else { return };
        for offset in 0..self.tracks.len() {
            let index = (index + offset) % self.tracks.len();
            if self.load(index, &mixer) {
                self.current = index;
                return;
            }
        }
    }

    fn load(&mut self, index: usize, mixer: &Mixer) -> bool {
        let track = &self.tracks[index];
        let source = match File::open(&track.path)
            .map_err(anyhow::Error::from)
            .and_then(|file| Ok(Decoder::try_from(file)?))
        {
            Ok(source) => source,
            Err(e) => {
                log::warn!("Failed to play {}: {e}", track.path.display());
                return false;
            }
        };
        let player = Player::connect_new(mixer);
        player.set_volume(self.volume);
        player.append(source);
        log::info!("Now playing: {}", track.name);
        self.player = Some(player);
        true
    }

    /// A random track other than the current one (xorshift; nothing here needs better).
    fn random_track(&mut self) -> usize {
        let count = self.tracks.len();
        if count < 2 {
            return 0;
        }
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.current + 1 + (self.rng % (count as u64 - 1)) as usize) % count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player_with(count: usize) -> MusicPlayer {
        let mut player = MusicPlayer::new(None, Path::new("does-not-exist"));
        player.tracks = (0..count)
            .map(|i| Track {
                file: TRACKS[i].0,
                path: PathBuf::from(format!("{i}.ogg")),
                name: TRACKS[i].1,
            })
            .collect();
        player
    }

    #[test]
    fn next_and_previous_wrap_around() {
        let mut player = player_with(3);
        player.next();
        player.next();
        assert_eq!(player.current, 2);
        player.next();
        assert_eq!(player.current, 0);
        player.previous();
        assert_eq!(player.current, 2);
        player.history.clear();
        player.previous();
        assert_eq!(player.current, 1);
    }

    #[test]
    fn shuffle_never_repeats_a_track_and_previous_goes_back() {
        let mut player = player_with(5);
        player.set_shuffle(true);
        let mut played = vec![player.current];
        for _ in 0..50 {
            let before = player.current;
            player.next();
            assert_ne!(player.current, before);
            played.push(player.current);
        }
        for expected in played.iter().rev().skip(1).take(10) {
            player.previous();
            assert_eq!(player.current, *expected);
        }
    }

    #[test]
    fn selects_a_remembered_track() {
        let mut player = player_with(3);
        player.select("2.ogg");
        assert_eq!(player.current_file(), Some("2.ogg"));
        player.select("not-a-track.ogg");
        assert_eq!(player.current_file(), Some("2.ogg"));
    }

    #[test]
    fn without_audio_nothing_plays() {
        let mut player = player_with(3);
        player.play();
        assert!(!player.is_playing());
        assert_eq!(player.status(), None);
    }
}
