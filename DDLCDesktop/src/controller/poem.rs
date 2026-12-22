//! DDLC's poem game: the user picks words one by one, and the character makes a poem of them.

use std::hash::{BuildHasher, RandomState};

use super::choice::ChoicePurpose;
use super::{Controller, Phase};
use crate::ai::Interaction;

const ROUNDS: usize = 8;
const WORDS_PER_ROUND: usize = 5;
const STOP: &str = "Never mind";

/// Words for each girl's taste (Sayori, Natsuki, Yuri, Monika), all mixed together.
#[rustfmt::skip]
const WORDS: [&str; 64] = [
    "sunshine", "raincloud", "breakfast", "friends", "heartache", "rainbow", "bed", "promise",
    "laughter", "empty", "home", "goodbye", "flowers", "warmth", "tears", "together",
    "cupcake", "kitty", "bubbles", "ribbon", "strawberry", "jump", "pout", "blanket",
    "candy", "fluffy", "secret", "skirt", "summer", "sparkle", "giggle", "shelf",
    "crimson", "lantern", "whisper", "labyrinth", "tea", "moonlight", "raven", "velvet",
    "portrait", "ink", "solitude", "incense", "eternity", "fog", "desire", "knife",
    "piano", "emerald", "static", "delete", "reality", "coffee", "script", "window",
    "infinite", "hole", "melody", "choice", "nothing", "light", "stage", "hello",
];

impl Controller {
    /// The "Poem" button.
    pub(super) fn start_poem(&mut self) {
        if self.can_start_turn() {
            self.poem = Some(Vec::new());
            self.input_mode_switchable = false;
            self.phase = Phase::AwaitingChoice;
            self.offer_words();
        }
    }

    fn offer_words(&mut self) {
        let picked = self.poem.clone().unwrap_or_default();
        let mut words: Vec<&str> =
            WORDS.into_iter().filter(|w| !picked.iter().any(|p| p == w)).collect();
        let random = RandomState::new();
        words.sort_by_cached_key(|word| random.hash_one(word));
        let mut options: Vec<String> =
            words[..WORDS_PER_ROUND].iter().map(|w| w.to_string()).collect();
        options.push(STOP.into());
        let prompt = format!("Pick a word for the poem. ({}/{ROUNDS})", picked.len() + 1);
        self.open_choice(ChoicePurpose::PoemWord, options, prompt, true);
    }

    pub(super) fn pick_poem_word(&mut self, word: String) {
        let Some(mut picked) = self.poem.take() else {
            return;
        };
        if word == STOP {
            self.resume_last_line();
            return;
        }
        picked.push(word);
        if picked.len() == ROUNDS {
            self.begin_think(Interaction::Poem(picked));
        } else {
            self.poem = Some(picked);
            self.offer_words();
        }
    }
}
