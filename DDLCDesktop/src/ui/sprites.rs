//! Resolving the character's [`Look`] to sprite files, with graceful fallbacks.
//!
//! The original threw (and crashed the app) if a sprite was missing, e.g. when an error
//! story showed Monika in another character's casual outfit. Missing sprites now fall back
//! to the normal outfit / default expression and are logged once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ai::response::Style;
use crate::character::Character;
use crate::character::profile::{
    DEFAULT_EXPRESSION, DEFAULT_POSE, WHOLE_POSE, leaning_sprite, tapping_sprite, turned_head,
};
use crate::controller::Look;
use crate::render::frame::Layer;

/// How far Natsuki's head moves to sit on her crossed-arms body.
const CROSSED_ARMS_HEAD: (i64, i64) = (18, 22);

pub struct CharacterSprites {
    /// Stacked from the bottom up.
    pub layers: Vec<Layer>,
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
        if let Some(layers) = self.whole_body(&dir, look, casual) {
            return CharacterSprites { layers };
        }

        let expression = match look.expression.strip_prefix("2t") {
            Some(face) if casual => format!("2bt{face}"), // Natsuki's turned heads show her collar
            _ => look.expression.clone(),
        };
        let head = self.first_existing(vec![
            dir.join(format!("{expression}.png")),
            dir.join(format!("{DEFAULT_EXPRESSION}.png")),
        ]);

        let mut body = |pose: &str, side: &str| {
            let pose = match pose {
                // Sayori has no casual version of it; her raised hands come closest.
                WHOLE_POSE if look.character == Character::Sayori => "2",
                WHOLE_POSE => DEFAULT_POSE,
                pose => pose,
            };
            let mut candidates = Vec::new();
            if casual {
                candidates.push(dir.join(format!("{pose}b{side}.png")));
                candidates.push(dir.join(format!("{DEFAULT_POSE}b{side}.png")));
            }
            candidates.push(dir.join(format!("{pose}{side}.png")));
            candidates.push(dir.join(format!("{DEFAULT_POSE}{side}.png")));
            self.first_existing(candidates)
        };
        let body_left = body(&look.pose_left, "l");
        let body_right = body(&look.pose_right, "r");

        // Head first: the collar of Yuri's jumper goes over her neck.
        CharacterSprites { layers: [head, body_left, body_right].map(|p| (p, (0, 0))).into() }
    }

    /// The layers of a pose drawn as one image, or `None` if it isn't one or doesn't go
    /// with this outfit or head.
    fn whole_body(&mut self, dir: &Path, look: &Look, casual: bool) -> Option<Vec<Layer>> {
        let expression = look.expression.as_str();
        let yuri_turned = look.character == Character::Yuri
            && matches!(expression, "a2" | "b2" | "c2" | "d2" | "e2");
        if look.pose_left != WHOLE_POSE && !yuri_turned {
            return None;
        }
        let body = if casual { "3b" } else { "3" };
        let layers = match look.character {
            Character::Monika => vec![(leaning_sprite(expression), (0, 0))],
            Character::Yuri => vec![(turned_head(expression), (0, 0)), (body, (0, 0))],
            Character::Natsuki if !expression.starts_with("2t") => {
                vec![(body, (0, 0)), (expression, CROSSED_ARMS_HEAD)]
            }
            Character::Sayori if !casual => vec![(tapping_sprite(expression), (0, 0))],
            _ => return None,
        };
        let layers: Vec<Layer> = layers
            .into_iter()
            .map(|(name, offset)| (dir.join(format!("{name}.png")), offset))
            .collect();
        layers.iter().all(|(path, _)| self.exists(path)).then_some(layers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every look the model can ask for uses its own files, never a fallback.
    #[test]
    fn every_look_has_its_sprites() {
        let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/images");
        if !images.is_dir() {
            return; // the game's images aren't part of the source
        }
        let mut sprites = SpriteResolver::new(images, PathBuf::new());
        for character in Character::ALL {
            let profile = character.profile();
            for style in [Style::Normal, Style::Casual] {
                if style == Style::Casual && !character.has_casual_outfit() {
                    continue;
                }
                for e in profile.expressions {
                    for p in profile.poses {
                        let mut look = Look::new(character);
                        look.expression = e.code.into();
                        (look.pose_left, look.pose_right) = (p.left.into(), p.right.into());
                        look.style = style;
                        sprites.character(&look);
                    }
                }
            }
        }
        let missing: Vec<_> = sprites.cache.iter().filter(|(_, exists)| !**exists).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
