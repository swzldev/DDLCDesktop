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

pub use client::{AiClient, PendingReply};
pub use request::{Endpoint, RequestContext};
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
    #[error("{0}")]
    Config(String),
    #[error("The AI's response could not be understood. Try a different model.")]
    Unparseable,
}
