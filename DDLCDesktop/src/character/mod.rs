//! Everything that is specific to one of the four characters: names, behaviour presets,
//! sprite codes and system prompts. Adding a character means adding a variant here plus a
//! profile in [`profile`] and prompts in [`prompts`].

pub mod profile;
pub mod prompts;

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Character {
    Monika,
    Yuri,
    Natsuki,
    Sayori,
}

impl Character {
    pub const ALL: [Character; 4] = [
        Character::Monika,
        Character::Yuri,
        Character::Natsuki,
        Character::Sayori,
    ];

    /// Display name ("Monika").
    pub fn name(self) -> &'static str {
        match self {
            Character::Monika => "Monika",
            Character::Yuri => "Yuri",
            Character::Natsuki => "Natsuki",
            Character::Sayori => "Sayori",
        }
    }

    /// Key used in `config.json` and as the sprite folder name ("monika").
    pub fn key(self) -> &'static str {
        match self {
            Character::Monika => "monika",
            Character::Yuri => "yuri",
            Character::Natsuki => "natsuki",
            Character::Sayori => "sayori",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    /// Numeric id of this character's chat history channel (stable on-disk format).
    pub fn channel_id(self) -> i64 {
        match self {
            Character::Monika => 0,
            Character::Yuri => 1,
            Character::Natsuki => 2,
            Character::Sayori => 3,
        }
    }

    /// Monika has no casual outfit sprites in the game files.
    pub fn has_casual_outfit(self) -> bool {
        self != Character::Monika
    }

    /// Named behaviour presets (excluding the implicit "default").
    pub fn presets(self) -> &'static [&'static str] {
        match self {
            Character::Monika => &["postgame", "romantic", "confident", "obsessive", "shy"],
            Character::Yuri => &["postgame", "romantic", "obsessive", "shy"],
            Character::Natsuki => &["postgame", "romantic", "hurt", "playful"],
            Character::Sayori => &["postgame", "depressed", "happy", "romantic", "obsessive"],
        }
    }

    pub fn supports_preset(self, preset: &str) -> bool {
        preset.is_empty() || preset == "default" || self.presets().contains(&preset)
    }

    pub fn profile(self) -> &'static profile::Profile {
        profile::profile(self)
    }
}

impl fmt::Display for Character {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for c in Character::ALL {
            assert_eq!(Character::from_key(c.key()), Some(c));
        }
    }

    #[test]
    fn default_presets_always_supported() {
        for c in Character::ALL {
            assert!(c.supports_preset(""));
            assert!(c.supports_preset("default"));
            assert!(c.supports_preset("postgame"));
        }
        assert!(!Character::Yuri.supports_preset("confident"));
    }
}
