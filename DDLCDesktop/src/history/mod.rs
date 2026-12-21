//! Per-character chat history.
//!
//! Each character has their own "channel" so switching characters never loses context.
//! Storage is behind the [`HistoryRepository`] trait so the backend can be swapped (e.g.
//! for SQLite) without touching the conversation logic.

mod json;
mod memory;

pub use json::JsonHistoryRepository;
pub use memory::MemoryStore;

use crate::character::Character;

#[derive(Debug, Clone, PartialEq)]
pub enum ChatEntry {
    /// Something the user did ("Max clicked Monika.", a chat message, ...).
    UserAction { timestamp: String, action: String },
    /// A condensed record of one AI reply.
    CharacterResponse {
        timestamp: String,
        sayings: Vec<String>,
        expression: String,
        pose: String,
        style: String,
        actions: Vec<String>,
    },
}

impl ChatEntry {
    pub fn user_action(action: impl Into<String>) -> Self {
        ChatEntry::UserAction {
            timestamp: crate::util::timestamp_now(),
            action: action.into(),
        }
    }
}

pub trait HistoryRepository {
    fn entries(&self, channel: Character) -> &[ChatEntry];
    fn append(&mut self, channel: Character, entry: ChatEntry);
    /// Takes back the last entry (a message that never got through).
    fn remove_last(&mut self, channel: Character);
    fn clear_channel(&mut self, channel: Character);
    fn clear_all(&mut self);
}
