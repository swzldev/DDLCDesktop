//! Building the request payload sent to the model.

use serde_json::{Value, json};

use crate::character::{Character, prompts};
use crate::config::{ApiProvider, Config};
use crate::history::ChatEntry;

/// How many of the most recent history entries are sent as proper multi-turn messages
/// (~3 exchanges). Anything older is summarised inside the system prompt.
const RECENT_TURNS: usize = 6;

/// Where and how to send a request.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub url: String,
    pub api_key: String,
}

impl Endpoint {
    pub fn from_config(config: &Config) -> Self {
        let url = match config.api {
            ApiProvider::OpenAi => "https://api.openai.com/v1/responses".to_string(),
            ApiProvider::OpenRouter => "https://openrouter.ai/api/v1/responses".to_string(),
            ApiProvider::Custom => config.custom_endpoint.trim().to_string(),
        };
        Self {
            url,
            api_key: config.api_key.trim().to_string(),
        }
    }
}

/// Snapshot of everything needed to build a prompt.
#[derive(Debug, Clone)]
pub struct RequestContext {
    pub character: Character,
    pub preset: String,
    pub pronouns: String,
    pub language: String,
    pub model: String,
    pub max_tokens: u32,
    pub history_size: u32,
}

impl RequestContext {
    pub fn from_config(config: &Config) -> Self {
        Self {
            character: config.character,
            preset: config.behaviour_preset.clone(),
            pronouns: config.pronouns.clone(),
            language: config.language.clone(),
            model: config.model.clone(),
            max_tokens: config.max_tokens,
            history_size: config.message_history_size,
        }
    }

    /// Builds the `v1/responses` payload.
    ///
    /// `history` must not include the current interaction, which is passed separately.
    pub fn build_payload(&self, history: &[ChatEntry], current: &ChatEntry) -> Value {
        let total = history.len();
        let start = total.saturating_sub(self.history_size as usize);
        let recent_start = start.max(total.saturating_sub(RECENT_TURNS));

        let mut system =
            prompts::system_prompt(self.character, &self.preset, &self.pronouns, &self.language);
        if recent_start > start {
            system.push_str("\n\nConversation so far:\n");
            for entry in &history[start..recent_start] {
                system.push_str(&self.format_entry(entry));
                system.push('\n');
            }
        }

        let mut messages = vec![json!({ "role": "system", "content": system })];
        for entry in history[recent_start..]
            .iter()
            .chain(std::iter::once(current))
        {
            messages.push(match entry {
                ChatEntry::UserAction { timestamp, action } => {
                    json!({ "role": "user", "content": format!("[{timestamp}] {action}") })
                }
                response => json!({ "role": "assistant", "content": response_json(response) }),
            });
        }

        let mut payload = json!({ "model": self.model, "input": messages });
        if self.max_tokens > 0 {
            payload["max_output_tokens"] = json!(self.max_tokens);
        }
        payload
    }

    /// One-line summary of an entry for the "Conversation so far" section.
    fn format_entry(&self, entry: &ChatEntry) -> String {
        match entry {
            ChatEntry::UserAction { timestamp, action } => format!("[{timestamp}] {action}"),
            ChatEntry::CharacterResponse {
                timestamp,
                sayings,
                expression,
                pose,
                actions,
                ..
            } => {
                let mut out = format!("[{timestamp}] {}", self.character.name());
                let looks: Vec<&str> = [expression.as_str(), pose.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                if !looks.is_empty() {
                    out.push_str(&format!(" ({})", looks.join(", ")));
                }
                out.push_str(": ");
                out.push_str(&sayings.join(" "));
                if !actions.is_empty() {
                    out.push_str(&format!("\n  Actions: [{}]", actions.join(", ")));
                }
                out
            }
        }
    }
}

/// The `text.format` that asks the API for a reply matching the prompt's JSON form
/// ("structured outputs"). Servers and models that can't do this get the same request
/// without it (see [`crate::ai::client`]); the prompt describes the form either way.
pub fn reply_format(character: Character) -> Value {
    let profile = character.profile();
    let interaction = json!({
        "type": "object",
        "properties": {
            "saying": { "type": "string" },
            "expression": { "type": "string", "enum": profile.expression_names() },
            "pose": { "type": "string", "enum": profile.pose_names() },
            "new_x": { "type": "integer", "description": "-1 to stay, or 0-100" },
            "new_scale": { "type": "integer", "description": "-1 to keep the size, or 1-10" },
        },
        "required": ["saying", "expression", "pose", "new_x", "new_scale"],
        "additionalProperties": false,
    });
    json!({
        "type": "json_schema",
        "name": "character_reply",
        "strict": true,
        "schema": {
            "type": "object",
            "properties": {
                "interactions": { "type": "array", "items": interaction },
                "style": { "type": "string", "enum": ["normal", "casual"] },
                "actions": { "type": "array", "items": { "type": "string" } },
            },
            "required": ["interactions", "style", "actions"],
            "additionalProperties": false,
        },
    })
}

/// Re-creates the JSON the model originally produced, so past replies look like its own.
fn response_json(entry: &ChatEntry) -> String {
    let ChatEntry::CharacterResponse {
        sayings,
        expression,
        pose,
        style,
        actions,
        ..
    } = entry
    else {
        return String::new();
    };
    let interactions: Vec<Value> = sayings
        .iter()
        .map(|saying| {
            json!({
                "saying": saying,
                "expression": expression,
                "pose": pose,
                "new_x": -1,
                "new_scale": -1,
            })
        })
        .collect();
    json!({ "interactions": interactions, "style": style, "actions": actions }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(history_size: u32) -> RequestContext {
        RequestContext {
            character: Character::Monika,
            preset: "default".into(),
            pronouns: "he/him".into(),
            language: "English".into(),
            model: "m".into(),
            max_tokens: 0,
            history_size,
        }
    }

    fn user(n: usize) -> ChatEntry {
        ChatEntry::UserAction {
            timestamp: "t".into(),
            action: format!("a{n}"),
        }
    }

    #[test]
    fn splits_history_into_summary_and_turns() {
        let history: Vec<_> = (0..10).map(user).collect();
        let payload = ctx(8).build_payload(&history, &user(99));
        let input = payload["input"].as_array().unwrap();
        // system + 6 recent + current
        assert_eq!(input.len(), 8);
        let system = input[0]["content"].as_str().unwrap();
        assert!(system.contains("[t] a2\n[t] a3\n"));
        assert!(!system.contains("a1\n"));
        assert_eq!(input[7]["content"], "[t] a99");
        assert!(payload.get("max_output_tokens").is_none());
    }

    #[test]
    fn reply_format_lists_the_characters_names() {
        let format = reply_format(Character::Monika);
        let item = &format["schema"]["properties"]["interactions"]["items"]["properties"];
        let expressions = item["expression"]["enum"].as_array().unwrap();
        assert!(expressions.contains(&json!("joyful")));
        let poses = item["pose"]["enum"].as_array().unwrap();
        assert!(poses.contains(&json!("one_hand_hip")));
    }

    #[test]
    fn zero_history_size_sends_no_history() {
        let history: Vec<_> = (0..4).map(user).collect();
        let payload = ctx(0).build_payload(&history, &user(9));
        assert_eq!(payload["input"].as_array().unwrap().len(), 2);
    }
}
