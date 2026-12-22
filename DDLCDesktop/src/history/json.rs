//! JSON-file backed history, compatible with the original `data/chat_sessions.json`
//! (format version 2).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{ChatEntry, HistoryRepository};
use crate::character::Character;
use crate::util::{read_if_exists, set_aside, write_json_atomic};

pub const FORMAT_VERSION: i64 = 2;

pub struct JsonHistoryRepository {
    path: PathBuf,
    channels: BTreeMap<i64, Vec<ChatEntry>>,
    /// Off if the file holds something unusable that couldn't be moved out of the way.
    writable: bool,
}

impl JsonHistoryRepository {
    /// Opens the history file, creating it if it is missing. One from an incompatible
    /// version, or that can't be read, is set aside first.
    pub fn open(path: PathBuf) -> Self {
        let mut repo = Self {
            path,
            channels: BTreeMap::new(),
            writable: true,
        };

        let loaded = match read_if_exists(&repo.path) {
            Ok(None) => {
                repo.save();
                return repo;
            }
            Ok(Some(text)) => serde_json::from_str::<Value>(&text)
                .map_err(|e| e.to_string())
                .and_then(|value| repo.load(&value)),
            Err(e) => Err(e.to_string()),
        };
        if let Err(reason) = loaded {
            repo.writable = set_aside(&repo.path, &reason);
            repo.save();
        }
        repo
    }

    fn load(&mut self, value: &Value) -> Result<(), String> {
        let version = value.get("version").and_then(Value::as_i64).unwrap_or(-1);
        if version != FORMAT_VERSION {
            return Err(format!("version {version}, not {FORMAT_VERSION}"));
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
        Ok(())
    }

    fn save(&self) {
        if !self.writable {
            return;
        }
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
    fn an_unusable_file_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat_sessions.json");
        let backup = dir.path().join("chat_sessions.json.bak");
        for bad in [&b"\xff\xfe"[..], b"{oops", br#"{"version":99,"channels":[]}"#] {
            std::fs::write(&path, bad).unwrap();
            let mut repo = JsonHistoryRepository::open(path.clone());
            assert_eq!(std::fs::read(&backup).unwrap(), bad);
            repo.append(Character::Yuri, ChatEntry::user_action("Hi"));
            let entries = JsonHistoryRepository::open(path.clone());
            assert_eq!(entries.entries(Character::Yuri).len(), 1);
        }

        // It can't be moved (a folder is in the way): then nothing is written at all.
        std::fs::write(&path, "{oops").unwrap();
        std::fs::remove_file(&backup).unwrap();
        std::fs::create_dir_all(backup.join("full")).unwrap();
        let mut repo = JsonHistoryRepository::open(path.clone());
        repo.append(Character::Yuri, ChatEntry::user_action("Hi"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{oops");
    }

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
