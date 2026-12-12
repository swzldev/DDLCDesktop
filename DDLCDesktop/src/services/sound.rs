//! UI sound effects: DDLC's own menu sounds, from `assets/gui/sfx`.
//!
//! The sounds are decoded once at startup and mixed into the audio output (see
//! [`open_output`]). If there is no audio device, or a sound file is missing, the app just
//! stays silent.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use rodio::buffer::SamplesBuffer;
use rodio::mixer::Mixer;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Source};

/// Opens the default audio device, which UI sounds and music share. Playback stops when
/// the returned handle is dropped.
pub fn open_output() -> Option<MixerDeviceSink> {
    match DeviceSinkBuilder::open_default_sink() {
        Ok(mut sink) => {
            sink.log_on_drop(false);
            Some(sink)
        }
        Err(e) => {
            log::warn!("No audio output, sounds and music are off: {e}");
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sfx {
    /// The pointer moved onto something clickable.
    Hover,
    /// Something was clicked.
    Select,
}

impl Sfx {
    fn file_name(self) -> &'static str {
        match self {
            Sfx::Hover => "hover.ogg",
            Sfx::Select => "select.ogg",
        }
    }
}

pub struct SoundPlayer {
    mixer: Option<Mixer>,
    hover: Option<SamplesBuffer>,
    select: Option<SamplesBuffer>,
}

impl SoundPlayer {
    /// Loads the sounds from `sfx_dir`, to play on `mixer`.
    pub fn new(mixer: Option<Mixer>, sfx_dir: &Path) -> Self {
        let load = |sfx: Sfx| {
            let path = sfx_dir.join(sfx.file_name());
            match decode(&path) {
                Ok(buffer) => Some(buffer),
                Err(e) => {
                    log::warn!("Failed to load sound {}: {e}", path.display());
                    None
                }
            }
        };
        Self {
            hover: load(Sfx::Hover),
            select: load(Sfx::Select),
            mixer,
        }
    }

    /// Plays `sfx` at `volume` (0–100). Sounds can overlap.
    pub fn play(&self, sfx: Sfx, volume: u32) {
        let Some(mixer) = &self.mixer else { return };
        let buffer = match sfx {
            Sfx::Hover => &self.hover,
            Sfx::Select => &self.select,
        };
        let Some(buffer) = buffer else { return };
        if volume == 0 {
            return;
        }
        mixer.add(buffer.clone().amplify(volume.min(100) as f32 / 100.0));
    }
}

/// Decodes a whole sound file into memory, so playing it later costs nothing.
fn decode(path: &Path) -> anyhow::Result<SamplesBuffer> {
    let decoder = Decoder::new(BufReader::new(File::open(path)?))?;
    let (channels, rate) = (decoder.channels(), decoder.sample_rate());
    let samples: Vec<_> = decoder.collect();
    Ok(SamplesBuffer::new(channels, rate, samples))
}
