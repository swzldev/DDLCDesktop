//! User configuration (`config.json`).
//!
//! The on-disk format is unchanged from the C++ version so existing installs keep working.
//! Loading is deliberately lenient: every field is read individually and a missing or
//! malformed value falls back to its default instead of discarding the whole file.
//!
//! The API key is the exception: it lives in the OS credential store (see [`secrets`]).
//! Older versions kept it in `config.json`; whenever the file still has one, loading
//! moves it into the credential store and removes it from the file.
//!
//! [`secrets`]: crate::secrets

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Map, Value, json};

use crate::character::Character;
use crate::secrets::{self, Keyring, SecretStore};
use crate::util::{read_if_exists, write_json_atomic};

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

/// Google's free models. Used with a Gemini key. The first answers by far the most often; the
/// others only allow 20 free requests a day.
pub const GEMINI_MODELS: [&str; 3] =
    ["gemini-3.5-flash-lite", "gemini-helium", "gemini-4-hydrogen"];

pub const MIN_AUTO_SPEED: i32 = 1;
pub const MAX_AUTO_SPEED: i32 = 5;
/// Highest UI sound and music volume (percent).
pub const MAX_SOUND_VOLUME: u32 = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    // application
    pub run_on_boot: bool,
    pub run_in_background: bool,
    pub auto_mode_speed: i32,

    // sounds
    /// Menu sounds when hovering over and clicking buttons.
    pub ui_sounds: bool,
    /// UI sound volume, 0–100.
    pub sound_volume: u32,
    /// Background music (DDLC's soundtrack).
    pub music_enabled: bool,
    /// Music volume, 0–100.
    pub music_volume: u32,
    /// Play the soundtrack in a random order.
    pub music_shuffle: bool,
    /// File name of the last track played (e.g. "2.ogg"); music starts there next time.
    /// Empty: the first track.
    pub music_track: String,

    // discord
    pub rpc_enable: bool,
    pub rpc_display_current_character: bool,

    // api
    pub api: ApiProvider,
    /// Kept in the credential store, not in `config.json` (see [`ConfigStore`]).
    pub api_key: String,
    pub model: String,
    pub custom_endpoint: String,
    /// Number of past history entries sent to the model. `0` disables history.
    pub message_history_size: u32,
    /// Output token limit. `0` means unlimited.
    pub max_tokens: u32,

    // backups for OpenRouter's free models
    /// A Gemini API key: with one, Google is asked as well (see `ai::request::routes`).
    /// Kept in the credential store only (see [`ConfigStore::save_gemini_key`]).
    pub gemini_key: String,
    /// A Groq API key: one more service to ask, kept like the Gemini key.
    pub groq_key: String,
    /// She only talks when spoken to: no first messages or visitors.
    pub quiet_mode: bool,

    // user
    pub pronouns: String,
    pub user_name: String,
    pub language: String,

    // behaviour
    pub behaviour_preset: String,
    pub character: Character,
    pub input_mode: InputMode,
    pub enable_window_controls: bool,

    // updates
    /// Check for a new version in the background at every start.
    pub check_updates_on_start: bool,
    /// Offer pre-release (beta) versions too.
    pub include_prereleases: bool,

    // flow
    /// Whether the fan-project disclaimer has been shown. Installs from before it existed
    /// see it once on their next start.
    pub disclaimer_shown: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            run_on_boot: false,
            run_in_background: false,
            auto_mode_speed: 3,
            ui_sounds: true,
            sound_volume: 50,
            music_enabled: true,
            music_volume: 40,
            music_shuffle: false,
            music_track: String::new(),
            rpc_enable: true,
            rpc_display_current_character: true,
            api: ApiProvider::OpenRouter,
            api_key: String::new(),
            model: "prime-intellect/intellect-4:free".into(),
            custom_endpoint: String::new(),
            message_history_size: 10_000, // As much as fits, see `ai::request`.
            max_tokens: 0,
            gemini_key: String::new(),
            groq_key: String::new(),
            quiet_mode: false,
            pronouns: "he/him".into(),
            user_name: "User".into(),
            language: "English".into(),
            behaviour_preset: "default".into(),
            character: Character::Monika,
            input_mode: InputMode::Text,
            enable_window_controls: true,
            check_updates_on_start: true,
            include_prereleases: false,
            disclaimer_shown: false,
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

        let mut config = Self {
            // older builds wrote "run_on_boot" but read "start_on_boot"; accept both
            run_on_boot: get("run_on_boot")
                .or_else(|| get("start_on_boot"))
                .and_then(Value::as_bool)
                .unwrap_or(d.run_on_boot),
            run_in_background: bool_or("run_in_background", d.run_in_background),
            auto_mode_speed: (int_or("auto_mode_speed", d.auto_mode_speed.into()) as i32)
                .clamp(MIN_AUTO_SPEED, MAX_AUTO_SPEED),
            ui_sounds: bool_or("ui_sounds", d.ui_sounds),
            sound_volume: int_or("sound_volume", d.sound_volume.into())
                .clamp(0, MAX_SOUND_VOLUME.into()) as u32,
            music_enabled: bool_or("music_enabled", d.music_enabled),
            music_volume: int_or("music_volume", d.music_volume.into())
                .clamp(0, MAX_SOUND_VOLUME.into()) as u32,
            music_shuffle: bool_or("music_shuffle", d.music_shuffle),
            music_track: str_or("music_track", &d.music_track),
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
            gemini_key: d.gemini_key,
            groq_key: d.groq_key,
            quiet_mode: false, // Below: it depends on the model.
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
            check_updates_on_start: bool_or("check_updates_on_start", d.check_updates_on_start),
            include_prereleases: bool_or("include_prereleases", d.include_prereleases),
            disclaimer_shown: bool_or("disclaimer_shown", d.disclaimer_shown),
        };
        // Nobody should pay for messages they didn't ask for, unless they turn this off.
        config.quiet_mode = bool_or("quiet_mode", !config.uses_free_model());
        config
    }

    /// Whether chatting costs nothing: a free OpenRouter model is chosen.
    pub fn uses_free_model(&self) -> bool {
        self.api == ApiProvider::OpenRouter && self.model.ends_with(":free")
    }

    /// The JSON for `config.json`. Leaves out the API key, which [`ConfigStore`] keeps
    /// in the credential store.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        let mut put = |k: &str, v: Value| {
            map.insert(k.to_string(), v);
        };
        put("api", json!(self.api.key()));
        put("run_on_boot", json!(self.run_on_boot));
        put("run_in_background", json!(self.run_in_background));
        put("auto_mode_speed", json!(self.auto_mode_speed));
        put("ui_sounds", json!(self.ui_sounds));
        put("sound_volume", json!(self.sound_volume));
        put("music_enabled", json!(self.music_enabled));
        put("music_volume", json!(self.music_volume));
        put("music_shuffle", json!(self.music_shuffle));
        put("music_track", json!(self.music_track));
        put("rpc_enable", json!(self.rpc_enable));
        put(
            "rpc_display_current_character",
            json!(self.rpc_display_current_character),
        );
        put("model", json!(self.model));
        put("custom_endpoint", json!(self.custom_endpoint));
        put("message_history_size", json!(self.message_history_size));
        put("max_tokens", json!(self.max_tokens));
        put("quiet_mode", json!(self.quiet_mode));
        put("pronouns", json!(self.pronouns));
        put("user_name", json!(self.user_name));
        put("language", json!(self.language));
        put("behaviour_preset", json!(self.behaviour_preset));
        put("character", json!(self.character.key()));
        put("enable_window_controls", json!(self.enable_window_controls));
        put("check_updates_on_start", json!(self.check_updates_on_start));
        put("include_prereleases", json!(self.include_prereleases));
        put("input_mode", json!(self.input_mode.key()));
        put("disclaimer_shown", json!(self.disclaimer_shown));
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

const API_KEY: &str = "api_key";

fn store_or_delete(store: &dyn SecretStore, key: &str) -> anyhow::Result<()> {
    if key.is_empty() { store.delete() } else { store.set(key) }
}

/// Loads and saves [`Config`] at a fixed path, with the API key in a [`SecretStore`].
pub struct ConfigStore {
    path: PathBuf,
    secrets: Box<dyn SecretStore>,
    gemini_secrets: Box<dyn SecretStore>,
    groq_secrets: Box<dyn SecretStore>,
    /// The API key the secret store holds, as far as we know; `None` if unknown (it
    /// couldn't be read or written). Saves skip the store when the key hasn't changed.
    stored_key: Mutex<Option<String>>,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self::with_secrets(
            path,
            Box::new(Keyring::new(secrets::API_KEY)),
            Box::new(Keyring::new(secrets::GEMINI_KEY)),
            Box::new(Keyring::new(secrets::GROQ_KEY)),
        )
    }

    pub fn with_secrets(
        path: PathBuf,
        secrets: Box<dyn SecretStore>,
        gemini_secrets: Box<dyn SecretStore>,
        groq_secrets: Box<dyn SecretStore>,
    ) -> Self {
        Self {
            path,
            secrets,
            gemini_secrets,
            groq_secrets,
            stored_key: Mutex::new(None),
        }
    }

    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// Loads the config, falling back to defaults if the file is missing or corrupt.
    pub fn load(&self) -> Config {
        let read = read_if_exists(&self.path).map_err(|e| e.to_string());
        let parsed = read.and_then(|text| match text {
            // Notepad may have put a byte order mark in front.
            Some(text) => serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
                .map_err(|e| e.to_string()),
            None => Ok(Value::Null),
        });
        let value = parsed.unwrap_or_else(|e| {
            log::warn!("config.json can't be used ({e}); using defaults");
            // The next save replaces it: keep what the user had.
            let _ = std::fs::copy(&self.path, self.path.with_extension("json.bak"));
            Value::Null
        });
        let mut config = Config::from_json(&value);
        config.gemini_key = self.gemini_secrets.get().ok().flatten().unwrap_or_default();
        config.groq_key = self.groq_secrets.get().ok().flatten().unwrap_or_default();

        let file_key = value.get(API_KEY).and_then(Value::as_str).unwrap_or("");
        if file_key.is_empty() {
            config.api_key = self.read_key();
        } else {
            // An API key in the file (from an older version, or a save that couldn't
            // reach the credential store): move it over. The file's key wins.
            self.save(&config);
            if self.stored_key() == Some(config.api_key.clone()) {
                log::info!("Moved the API key from config.json to the credential store");
            }
        }
        config
    }

    /// Stores the Gemini key, or removes it if empty. It never goes in `config.json`.
    pub fn save_gemini_key(&self, key: &str) -> anyhow::Result<()> {
        store_or_delete(&*self.gemini_secrets, key)
    }

    /// The same for the Groq key.
    pub fn save_groq_key(&self, key: &str) -> anyhow::Result<()> {
        store_or_delete(&*self.groq_secrets, key)
    }

    pub fn save(&self, config: &Config) {
        let mut json = config.to_json();
        if !self.store_key(&config.api_key) {
            // Better in the file than lost; the next load tries the store again.
            json[API_KEY] = json!(config.api_key);
        }
        if let Err(e) = write_json_atomic(&self.path, &json) {
            log::error!("Failed to save config to {}: {e}", self.path.display());
        }
    }

    fn stored_key(&self) -> Option<String> {
        self.stored_key.lock().map(|k| k.clone()).unwrap_or(None)
    }

    fn set_stored_key(&self, key: Option<String>) {
        if let Ok(mut stored) = self.stored_key.lock() {
            *stored = key;
        }
    }

    fn read_key(&self) -> String {
        match self.secrets.get() {
            Ok(key) => {
                let key = key.unwrap_or_default();
                self.set_stored_key(Some(key.clone()));
                key
            }
            Err(e) => {
                log::warn!("Couldn't read the API key from the credential store: {e:#}");
                self.set_stored_key(None);
                String::new()
            }
        }
    }

    /// Puts `key` in the credential store. Returns whether it is there (an empty key
    /// needs nothing stored).
    fn store_key(&self, key: &str) -> bool {
        let stored = self.stored_key();
        if stored.as_deref() == Some(key) {
            return true;
        }
        let result = if !key.is_empty() {
            self.secrets.set(key)
        } else if stored.is_none() {
            // The stored key couldn't be read; don't delete what may be a good key.
            return true;
        } else {
            self.secrets.delete()
        };
        match result {
            Ok(()) => {
                self.set_stored_key(Some(key.to_string()));
                true
            }
            Err(e) => {
                log::warn!("Couldn't save the API key to the credential store: {e:#}");
                self.set_stored_key(None);
                key.is_empty()
            }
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
            disclaimer_shown: true,
            check_updates_on_start: false,
            include_prereleases: true,
            ..Config::default()
        };
        assert_eq!(Config::from_json(&cfg.to_json()), cfg);
    }

    use crate::secrets::testing::{BrokenSecrets, MemorySecrets};

    fn store_in(dir: &tempfile::TempDir, secrets: impl SecretStore + 'static) -> ConfigStore {
        ConfigStore::with_secrets(
            dir.path().join("config.json"),
            Box::new(secrets),
            Box::new(MemorySecrets::default()),
            Box::new(MemorySecrets::default()),
        )
    }

    fn file(dir: &tempfile::TempDir) -> Value {
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("config.json")).unwrap())
            .unwrap()
    }

    #[test]
    fn moves_api_key_out_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("config.json"),
            r#"{"api_key": "sk-old", "user_name": "Max"}"#,
        )
        .unwrap();
        let secrets = MemorySecrets::default();
        *secrets.0.lock().unwrap() = Some("sk-other-install".into());

        let config = store_in(&dir, secrets.clone()).load();
        assert_eq!(config.api_key, "sk-old");
        assert_eq!(config.user_name, "Max");
        assert_eq!(secrets.0.lock().unwrap().as_deref(), Some("sk-old"));
        assert!(file(&dir).get("api_key").is_none());

        // Next start reads it from the store.
        let store = store_in(&dir, secrets.clone());
        let mut config = store.load();
        assert_eq!(config.api_key, "sk-old");

        // Clearing the key in settings removes it from the store.
        config.api_key.clear();
        store.save(&config);
        assert_eq!(*secrets.0.lock().unwrap(), None);
    }

    #[test]
    fn keeps_api_key_in_the_file_without_a_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(&dir, BrokenSecrets);
        let config = Config {
            api_key: "sk-1".into(),
            ..Config::default()
        };
        store.save(&config);
        assert_eq!(file(&dir)["api_key"], "sk-1");
        assert_eq!(store_in(&dir, BrokenSecrets).load().api_key, "sk-1");

        // Once the store works again, the key moves over.
        let secrets = MemorySecrets::default();
        assert_eq!(store_in(&dir, secrets.clone()).load().api_key, "sk-1");
        assert_eq!(secrets.0.lock().unwrap().as_deref(), Some("sk-1"));
        assert!(file(&dir).get("api_key").is_none());
    }

    #[test]
    fn gemini_key_stays_out_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let gemini = MemorySecrets::default();
        let store = ConfigStore::with_secrets(
            dir.path().join("config.json"),
            Box::new(MemorySecrets::default()),
            Box::new(gemini.clone()),
            Box::new(MemorySecrets::default()),
        );
        store.save_gemini_key("g-1").unwrap();
        let config = store.load();
        assert_eq!(config.gemini_key, "g-1");
        store.save(&config);
        assert!(!file(&dir).to_string().contains("g-1"));

        store.save_gemini_key("").unwrap();
        assert_eq!(*gemini.0.lock().unwrap(), None);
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
        assert_eq!(cfg.max_tokens, Config::default().max_tokens);
    }

    #[test]
    fn quiet_by_default_where_messages_cost_money() {
        let quiet = |json| Config::from_json(&json).quiet_mode;
        assert!(!quiet(json!({ "model": "a/b:free" })));
        assert!(quiet(json!({ "model": "a/b" })));
        assert!(quiet(json!({ "api": "openai", "model": "gpt" })));
        assert!(!quiet(json!({ "model": "a/b", "quiet_mode": false })));
    }

    #[test]
    fn sound_settings() {
        let cfg = Config::from_json(&json!({}));
        assert!(cfg.ui_sounds);
        assert_eq!(cfg.sound_volume, 50);

        let cfg = Config::from_json(&json!({ "ui_sounds": false, "sound_volume": 250 }));
        assert!(!cfg.ui_sounds);
        assert_eq!(cfg.sound_volume, MAX_SOUND_VOLUME);
        assert!(cfg.music_enabled);
        assert_eq!(cfg.music_volume, 40);
        assert_eq!(Config::from_json(&cfg.to_json()), cfg);
    }
}
