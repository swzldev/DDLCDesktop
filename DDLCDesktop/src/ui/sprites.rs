//! Resolving the character's [`Look`] to sprite files, with graceful fallbacks.
//!
//! The original threw (and crashed the app) if a sprite was missing, e.g. when an error
//! story showed Monika in another character's casual outfit. Missing sprites now fall back
//! to the normal outfit / default expression and are logged once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ai::response::Style;
use crate::character::profile::{DEFAULT_EXPRESSION, DEFAULT_POSE};
use crate::controller::Look;

pub struct CharacterSprites {
    pub body_left: PathBuf,
    pub body_right: PathBuf,
    pub head: PathBuf,
}

pub struct SpriteResolver {
    images: PathBuf,
    gui: PathBuf,
    cache: HashMap<PathBuf, bool>,
}

impl SpriteResolver {
    pub fn new(images: PathBuf, gui: PathBuf) -> Self {
        Self {
            images,
            gui,
            cache: HashMap::new(),
        }
    }

    pub fn textbox(&self) -> PathBuf {
        self.gui.join("textbox.png")
    }

    pub fn popup_frame(&self) -> PathBuf {
        self.gui.join("frame.png")
    }

    /// Background of a choice-menu button.
    pub fn choice_button(&self, hovered: bool) -> PathBuf {
        let state = if hovered { "hover" } else { "idle" };
        self.gui
            .join("button")
            .join(format!("choice_{state}_background.png"))
    }

    fn exists(&mut self, path: &Path) -> bool {
        *self.cache.entry(path.to_path_buf()).or_insert_with(|| {
            let exists = path.is_file();
            if !exists {
                log::warn!("Sprite not found: {}", path.display());
            }
            exists
        })
    }

    /// First candidate file that exists (or the last candidate if none do).
    fn first_existing(&mut self, candidates: Vec<PathBuf>) -> PathBuf {
        let last = candidates.last().cloned().unwrap_or_default();
        candidates
            .into_iter()
            .find(|p| self.exists(p))
            .unwrap_or(last)
    }

    pub fn character(&mut self, look: &Look) -> CharacterSprites {
        let dir = self.images.join(look.character.key());
        let casual = look.style == Style::Casual;

        let mut body = |pose: &str, side: &str| {
            let mut candidates = Vec::new();
            if casual {
                candidates.push(dir.join(format!("{pose}b{side}.png")));
            }
            candidates.push(dir.join(format!("{pose}{side}.png")));
            candidates.push(dir.join(format!("{DEFAULT_POSE}{side}.png")));
            self.first_existing(candidates)
        };
        let body_left = body(&look.pose_left, "l");
        let body_right = body(&look.pose_right, "r");

        let head = self.first_existing(vec![
            dir.join(format!("{}.png", look.expression)),
            dir.join(format!("{DEFAULT_EXPRESSION}.png")),
        ]);

        CharacterSprites {
            body_left,
            body_right,
            head,
        }
    }
}
