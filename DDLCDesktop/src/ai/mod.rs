//! Talking to the language model.
//!
//! * [`request`]  – turns history + the latest interaction into a `v1/responses` payload.
//! * [`response`] – turns the raw model output into a [`Reply`] (pure, unit-tested).
//! * [`client`]   – runs requests on a background async runtime with real cancellation.
//! * [`validate`] – checks an API key or model before it is saved.
//!
//! The conversation history itself is owned by the UI thread; the background task only
//! ever sees an immutable, fully-built request, so there is no shared mutable state.

pub mod client;
pub mod request;
pub mod response;
pub mod validate;

pub use client::{AiClient, Pending, PendingReply};
pub use request::{Endpoint, RequestContext, routes, services};
pub use response::Reply;
pub use validate::{CheckOutcome, PendingCheck};

use crate::character::Character;

/// Something the user did that the character should react to.
#[derive(Debug, Clone, PartialEq)]
pub enum Interaction {
    Click,
    WindowOpen,
    /// One of the suggested actions was picked (1-based index).
    ChoiceMade {
        text: String,
        index: usize,
    },
    CustomMessage(String),
    /// The user picked words for a poem (DDLC's poem game).
    Poem(Vec<String>),
    /// The character starts talking on her own.
    ReachOut,
    /// Another club member drops by and the two of them talk.
    Visit(Character),
}

impl Interaction {
    /// How this interaction is described to the model / stored in history.
    pub fn describe(&self, user: &str, character: Character) -> String {
        let name = character.name();
        match self {
            Interaction::Click => format!("{user} clicked {name}."),
            Interaction::WindowOpen => format!("{user} opened {name}'s window."),
            Interaction::ChoiceMade { text, index } => {
                format!("{user}: \"{text}\" (Choice {index})")
            }
            Interaction::CustomMessage(text) => format!("{user}: \"{text}\""),
            Interaction::Poem(words) => format!(
                "{user} plays the poem game and picks these words: {}. {name} writes a \
                 poem in her own style using all of them, as long as it wants to be: each verse \
                 is one narration saying of at most 3 short lines. Then she tells {user} how \
                 she feels about the words they chose.",
                words.join(", ")
            ),
            Interaction::ReachOut => format!(
                "It is {}. {user} hasn't said anything for a while, so {name} speaks up first: \
                 a thought, a question or something she remembers \
                 about {user}. She picks a new subject and doesn't complain about the silence.",
                chrono::Local::now().format("%A, %H:%M")
            ),
            Interaction::Visit(visitor) => format!("{visitor} drops by to see {name}."),
        }
    }

    /// Whether the character did this on her own: nobody waits for it, so nobody needs to
    /// hear about it if it fails.
    pub fn unprompted(&self) -> bool {
        matches!(self, Interaction::ReachOut | Interaction::Visit(_))
    }

    pub fn visitor(&self) -> Option<Character> {
        match self {
            Interaction::Visit(visitor) => Some(*visitor),
            _ => None,
        }
    }

}

/// The description stored in history when the user closes the window.
pub fn describe_close(user: &str, character: Character) -> String {
    format!("{user} closed {}'s window.", character.name())
}

/// Why a request failed. The message is shown to the user in the error story.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AiError {
    #[error("{0}")]
    Api(String),
    #[error("{0}")]
    Transport(String),
    #[error("The model went silent instead of answering.")]
    Stalled,
    #[error("{0}")]
    Config(String),
    #[error("The AI's response could not be understood. Try a different model.")]
    Unparseable,
}

impl AiError {
    /// Too many requests for now, from this user or from everyone sharing the model.
    pub fn is_rate_limit(&self) -> bool {
        let AiError::Api(message) = self else {
            return false;
        };
        message.contains("[code 429]") || message.contains("free-models-per-")
    }

    /// Google's free limit for today is used up.
    pub fn is_spent_for_today(&self) -> bool {
        matches!(self, AiError::Api(message) if message.contains("per day limit"))
    }

    /// It passes without the user changing a setting.
    pub fn is_temporary(&self) -> bool {
        self.is_busy()
            || self.is_rate_limit()
            || matches!(self, AiError::Transport(_))
            || matches!(self, AiError::Api(m) if m.contains("exceeded your current quota"))
    }

    /// Nothing is wrong, the models just have no room at the moment: worth another try
    /// soon. Not when the day's free requests are used up.
    pub fn is_busy(&self) -> bool {
        match self {
            AiError::Stalled => true,
            AiError::Api(message) => ["[code 429]", "[code 503]", "high demand", "Rate limit reached"]
                .iter()
                .any(|sign| message.contains(sign)),
            _ => false,
        }
    }
}
