//! User configuration (`config.json`).
//!
//! The on-disk format is unchanged from the C++ version so existing installs keep working.
//! Loading is deliberately lenient: every field is read individually and a missing or
//! malformed value falls back to its default instead of discarding the whole file.

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::character::Character;
use crate::util::write_json_atomic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiProvider {
    OpenAi,
    OpenRouter,
    Custom,
}

impl ApiProvider {
    pub fn key(self) -> &'static str {
        match self {
            ApiProvider::OpenAi => "openai",
            ApiProvider::OpenRouter => "openrouter",
            ApiProvider::Custom => "custom",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ApiProvider::OpenAi => "OpenAI",
            ApiProvider::OpenRouter => "OpenRouter",
            ApiProvider::Custom => "Custom",
        }
    }

    /// Parses a provider name case-insensitively ("OpenAI", "openrouter", ...).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "openai" => Some(ApiProvider::OpenAi),
            "openrouter" => Some(ApiProvider::OpenRouter),
            "custom" => Some(ApiProvider::Custom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Choice,
    Text,
}

impl InputMode {
    pub fn key(self) -> &'static str {
        match self {
            InputMode::Choice => "choice",
            InputMode::Text => "text",
        }
    }
}

pub const MIN_AUTO_SPEED: i32 = 1;
pub const MAX_AUTO_SPEED: i32 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    // application
    pub run_on_boot: bool,
    pub run_in_background: bool,
    pub auto_mode_speed: i32,

    // discord
    pub rpc_enable: bool,
    pub rpc_display_current_character: bool,

    // api
    pub api: ApiProvider,
    pub api_key: String,
    pub model: String,
    pub custom_endpoint: String,
    /// Number of past history entries sent to the model. `0` disables history.
    pub message_history_size: u32,
    /// Output token limit. `0` means unlimited.
    pub max_tokens: u32,

    // user
    pub pronouns: String,
    pub user_name: String,
    pub language: String,

    // behaviour
    pub behaviour_preset: String,
    pub character: Character,
    pub input_mode: InputMode,
    pub enable_window_controls: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            run_on_boot: false,
            run_in_background: false,
            auto_mode_speed: 3,
            rpc_enable: true,
            rpc_display_current_character: true,
            api: ApiProvider::OpenRouter,
            api_key: String::new(),
            model: "meta-llama/llama-3.3-70b-instruct".into(),
            custom_endpoint: String::new(),
            message_history_size: 6,
            max_tokens: 2000,
            pronouns: "he/him".into(),
            user_name: "User".into(),
            language: "English".into(),
            behaviour_preset: "default".into(),
            character: Character::Monika,
            input_mode: InputMode::Text,
            enable_window_controls: true,
        }
    }
}

impl Config {
    /// Builds a config from parsed JSON, using defaults for anything missing or invalid.
    pub fn from_json(value: &Value) -> Self {
        let d = Config::default();
        let obj = value.as_object();
        let get = |key: &str| obj.and_then(|o| o.get(key));
        let bool_or = |key: &str, def: bool| get(key).and_then(Value::as_bool).unwrap_or(def);
        let str_or =
            |key: &str, def: &str| get(key).and_then(Value::as_str).unwrap_or(def).to_string();
        let int_or = |key: &str, def: i64| get(key).and_then(Value::as_i64).unwrap_or(def);

        Self {
            // older builds wrote "run_on_boot" but read "start_on_boot"; accept both
            run_on_boot: get("run_on_boot")
                .or_else(|| get("start_on_boot"))
                .and_then(Value::as_bool)
                .unwrap_or(d.run_on_boot),
            run_in_background: bool_or("run_in_background", d.run_in_background),
            auto_mode_speed: (int_or("auto_mode_speed", d.auto_mode_speed.into()) as i32)
                .clamp(MIN_AUTO_SPEED, MAX_AUTO_SPEED),
            rpc_enable: bool_or("rpc_enable", d.rpc_enable),
            rpc_display_current_character: bool_or(
                "rpc_display_current_character",
                d.rpc_display_current_character,
            ),
            api: get("api")
                .and_then(Value::as_str)
                .and_then(ApiProvider::parse)
                .unwrap_or(d.api),
            api_key: str_or("api_key", &d.api_key),
            model: str_or("model", &d.model),
            custom_endpoint: str_or("custom_endpoint", &d.custom_endpoint),
            message_history_size: int_or("message_history_size", d.message_history_size.into())
                .clamp(0, u32::MAX.into()) as u32,
            max_tokens: int_or("max_tokens", d.max_tokens.into()).clamp(0, u32::MAX.into()) as u32,
            pronouns: str_or("pronouns", &d.pronouns),
            user_name: str_or("user_name", &d.user_name),
            language: str_or("language", &d.language),
            behaviour_preset: str_or("behaviour_preset", &d.behaviour_preset),
            character: get("character")
                .and_then(Value::as_str)
                .and_then(Character::from_key)
                .unwrap_or(d.character),
            input_mode: match get("input_mode").and_then(Value::as_str) {
                Some("choice") => InputMode::Choice,
                _ => InputMode::Text,
            },
            enable_window_controls: bool_or("enable_window_controls", d.enable_window_controls),
        }
    }

    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        let mut put = |k: &str, v: Value| {
            map.insert(k.to_string(), v);
        };
        put("api", json!(self.api.key()));
        put("run_on_boot", json!(self.run_on_boot));
        put("run_in_background", json!(self.run_in_background));
        put("auto_mode_speed", json!(self.auto_mode_speed));
        put("rpc_enable", json!(self.rpc_enable));
        put(
            "rpc_display_current_character",
            json!(self.rpc_display_current_character),
        );
        put("api_key", json!(self.api_key));
        put("model", json!(self.model));
        put("custom_endpoint", json!(self.custom_endpoint));
        put("message_history_size", json!(self.message_history_size));
        put("max_tokens", json!(self.max_tokens));
        put("pronouns", json!(self.pronouns));
        put("user_name", json!(self.user_name));
        put("language", json!(self.language));
        put("behaviour_preset", json!(self.behaviour_preset));
        put("character", json!(self.character.key()));
        put("enable_window_controls", json!(self.enable_window_controls));
        put("input_mode", json!(self.input_mode.key()));
        Value::Object(map)
    }

    /// The user's name as it should appear in narration ("The user" if unset).
    pub fn display_user_name(&self) -> &str {
        if self.user_name.is_empty() {
            "The user"
        } else {
            &self.user_name
        }
    }
}

/// Loads and saves [`Config`] at a fixed path.
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// Loads the config, falling back to defaults if the file is missing or corrupt.
    pub fn load(&self) -> Config {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(_) => return Config::default(),
        };
        match serde_json::from_str::<Value>(&text) {
            Ok(value) => Config::from_json(&value),
            Err(e) => {
                log::warn!("config.json is not valid JSON ({e}); using defaults");
                Config::default()
            }
        }
    }

    pub fn save(&self, config: &Config) {
        if let Err(e) = write_json_atomic(&self.path, &config.to_json()) {
            log::error!("Failed to save config to {}: {e}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let cfg = Config {
            api: ApiProvider::Custom,
            character: Character::Natsuki,
            input_mode: InputMode::Choice,
            max_tokens: 0,
            ..Config::default()
        };
        assert_eq!(Config::from_json(&cfg.to_json()), cfg);
    }

    #[test]
    fn lenient_loading() {
        let cfg = Config::from_json(&json!({
            "api": "nonsense",
            "auto_mode_speed": 99,
            "character": "yuri",
            "start_on_boot": true,
            "max_tokens": "lots",
        }));
        assert_eq!(cfg.api, ApiProvider::OpenRouter);
        assert_eq!(cfg.auto_mode_speed, MAX_AUTO_SPEED);
        assert_eq!(cfg.character, Character::Yuri);
        assert!(cfg.run_on_boot);
        assert_eq!(cfg.max_tokens, 2000);
    }
}
