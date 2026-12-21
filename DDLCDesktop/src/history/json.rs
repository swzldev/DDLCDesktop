//! JSON-file backed history, compatible with the original `data/chat_sessions.json`
//! (format version 2).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{ChatEntry, HistoryRepository};
use crate::character::Character;
use crate::util::write_json_atomic;

pub const FORMAT_VERSION: i64 = 2;

pub struct JsonHistoryRepository {
    path: PathBuf,
    channels: BTreeMap<i64, Vec<ChatEntry>>,
}

impl JsonHistoryRepository {
    /// Opens the history file, creating it (or starting fresh) if it is missing,
    /// from an incompatible version, or unreadable.
    pub fn open(path: PathBuf) -> Self {
        let mut repo = Self {
            path,
            channels: BTreeMap::new(),
        };

        match std::fs::read_to_string(&repo.path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => repo.load(&value),
                Err(e) => {
                    log::warn!("History file is corrupt ({e}); starting fresh");
                    let mut backup = repo.path.as_os_str().to_owned();
                    backup.push(".bak");
                    let _ = std::fs::rename(&repo.path, backup);
                    repo.save();
                }
            },
            Err(_) => repo.save(),
        }
        repo
    }

    fn load(&mut self, value: &Value) {
        let version = value.get("version").and_then(Value::as_i64).unwrap_or(-1);
        if version != FORMAT_VERSION {
            log::info!(
                "History file version {version} is not supported (current: {FORMAT_VERSION}), resetting."
            );
            self.save();
            return;
        }

        let channels = value.get("channels").and_then(Value::as_array);
        for channel in channels.into_iter().flatten() {
            let Some(id) = channel.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let entries = channel
                .get("entries")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(entry_from_json).collect())
                .unwrap_or_default();
            self.channels.insert(id, entries);
        }
    }

    fn save(&self) {
        let channels: Vec<Value> = self
            .channels
            .iter()
            .map(|(id, entries)| {
                json!({
                    "id": id,
                    "entries": entries.iter().map(entry_to_json).collect::<Vec<_>>(),
                })
            })
            .collect();
        let doc = json!({ "version": FORMAT_VERSION, "channels": channels });
        if let Err(e) = write_json_atomic(&self.path, &doc) {
            log::error!(
                "Failed to save chat history to {}: {e}",
                self.path.display()
            );
        }
    }
}

impl HistoryRepository for JsonHistoryRepository {
    fn entries(&self, channel: Character) -> &[ChatEntry] {
        self.channels
            .get(&channel.channel_id())
            .map_or(&[], Vec::as_slice)
    }

    fn append(&mut self, channel: Character, entry: ChatEntry) {
        self.channels
            .entry(channel.channel_id())
            .or_default()
            .push(entry);
        self.save();
    }

    fn remove_last(&mut self, channel: Character) {
        if let Some(entries) = self.channels.get_mut(&channel.channel_id()) {
            entries.pop();
            self.save();
        }
    }

    fn clear_channel(&mut self, channel: Character) {
        self.channels.remove(&channel.channel_id());
        self.save();
    }

    fn clear_all(&mut self) {
        self.channels.clear();
        self.save();
    }
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

fn entry_from_json(v: &Value) -> Option<ChatEntry> {
    let timestamp = str_field(v, "timestamp");
    match v.get("type").and_then(Value::as_str)? {
        "user_action" => Some(ChatEntry::UserAction {
            timestamp,
            action: str_field(v, "action"),
        }),
        "character_response" => Some(ChatEntry::CharacterResponse {
            timestamp,
            sayings: str_list(v, "sayings"),
            expression: str_field(v, "expression"),
            pose: str_field(v, "pose"),
            style: str_field(v, "style"),
            actions: str_list(v, "actions"),
        }),
        _ => None,
    }
}

fn entry_to_json(entry: &ChatEntry) -> Value {
    match entry {
        ChatEntry::UserAction { timestamp, action } => json!({
            "timestamp": timestamp,
            "type": "user_action",
            "action": action,
        }),
        ChatEntry::CharacterResponse {
            timestamp,
            sayings,
            expression,
            pose,
            style,
            actions,
        } => json!({
            "timestamp": timestamp,
            "type": "character_response",
            "sayings": sayings,
            "expression": expression,
            "pose": pose,
            "style": style,
            "actions": actions,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_and_reloads() {
        let dir = std::env::temp_dir().join(format!("ddlcd-history-{}", std::process::id()));
        let path = dir.join("chat_sessions.json");
        let _ = std::fs::remove_dir_all(&dir);

        let mut repo = JsonHistoryRepository::open(path.clone());
        repo.append(Character::Yuri, ChatEntry::user_action("hello"));
        repo.append(
            Character::Yuri,
            ChatEntry::CharacterResponse {
                timestamp: "t".into(),
                sayings: vec!["hi".into()],
                expression: "smile".into(),
                pose: "neutral".into(),
                style: "normal".into(),
                actions: vec!["wave".into()],
            },
        );

        let reloaded = JsonHistoryRepository::open(path);
        assert_eq!(
            reloaded.entries(Character::Yuri),
            repo.entries(Character::Yuri)
        );
        assert!(reloaded.entries(Character::Monika).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
