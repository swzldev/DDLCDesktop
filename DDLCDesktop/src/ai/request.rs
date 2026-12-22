//! Building the request payload sent to the model.

use serde_json::{Value, json};

use crate::character::{Character, prompts};
use crate::config::{ApiProvider, Config, GEMINI_MODELS};
use crate::history::ChatEntry;

/// At least this many of the most recent history entries are sent as proper multi-turn
/// messages (~3 exchanges). Anything older is part of the system prompt.
const RECENT_TURNS: usize = 6;
/// In a chat longer than this, the line between the two and the start of what is sent move
/// this many entries at a time. In between, each message only adds to the one before, and services answer sooner
/// when they have seen the beginning already.
const HISTORY_STEP: usize = 20;
/// How much of the conversation is sent, in characters (~50,000 tokens): room for months of
/// chat within what the free models can read.
const HISTORY_CHARS: usize = 200_000;
/// The same where it costs money or has to fit a local model (~6,000 tokens).
const MODEST_HISTORY_CHARS: usize = 24_000;

/// OpenRouter's router that picks any free model able to take the request: the last
/// resort, as free models come and go and are often rate-limited upstream.
pub const FREE_ROUTER: &str = "openrouter/free";

/// OpenRouter's free models for chat, in the order they are tried.
const FREE_CHAT: [&str; 2] = ["prime-intellect/intellect-4:free", "~z-ai/glm-latest:free"];
/// Asked after those and Gemini. With the user's own Google key on OpenRouter it has its
/// own limits, so it can answer while the others are full.
const FREE_SPARE: &str = "google/gemma-4-31b-it:free";

/// Google's own API, in the `chat/completions` format.
const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions";

/// Groq: small free limits, but very fast and on hardware of its own, so it isn't full when
/// the others are.
pub const GROQ_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
const GROQ_MODEL: &str = "qwen/qwen3.8-27b";
/// Its free 8000 tokens a minute cover the prompt and the longest reply allowed, so both are kept
/// short.
const GROQ_MAX_TOKENS: u32 = 2500;
const GROQ_HISTORY: u32 = 6;
const GROQ_MEMORIES: usize = 20;

/// The wire format of an endpoint, told apart by its URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiFormat {
    /// `.../v1/responses`
    Responses,
    /// `.../v1/chat/completions` (most local servers only offer this one)
    ChatCompletions,
}

impl ApiFormat {
    pub fn of(url: &str) -> Self {
        if url.trim().trim_end_matches('/').ends_with("/chat/completions") {
            ApiFormat::ChatCompletions
        } else {
            ApiFormat::Responses
        }
    }

    /// The payload field limiting the reply length.
    pub fn token_key(self) -> &'static str {
        match self {
            ApiFormat::Responses => "max_output_tokens",
            ApiFormat::ChatCompletions => "max_tokens",
        }
    }
}

/// Where and how to send a request. No `Debug`: the key must not end up in a log.
#[derive(Clone)]
pub struct Endpoint {
    pub url: String,
    pub api_key: String,
    pub format: ApiFormat,
}

impl Endpoint {
    pub fn new(url: impl Into<String>, api_key: impl Into<String>) -> Self {
        let url = url.into();
        Self {
            format: ApiFormat::of(&url),
            url,
            api_key: api_key.into(),
        }
    }

    pub fn from_config(config: &Config) -> Self {
        let url = match config.api {
            ApiProvider::OpenAi => "https://api.openai.com/v1/responses".to_string(),
            ApiProvider::OpenRouter => "https://openrouter.ai/api/v1/responses".to_string(),
            ApiProvider::Custom => config.custom_endpoint.trim().to_string(),
        };
        Self::new(url, config.api_key.trim())
    }

    pub fn gemini(config: &Config) -> Self {
        Self::new(GEMINI_URL, config.gemini_key.trim())
    }

    pub fn groq(config: &Config) -> Self {
        Self::new(GROQ_URL, config.groq_key.trim())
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
    pub format: ApiFormat,
    /// How much of the conversation fits, in characters.
    pub history_chars: usize,
    /// OpenRouter's own fields (reasoning effort) are added.
    pub openrouter: bool,
    /// Lasting facts about the user, oldest first.
    pub memories: Vec<String>,
    /// How many older ones were left out (the rest keep their numbers).
    pub first_memory: usize,
    /// Another club member who takes part in this reply.
    pub visitor: Option<Character>,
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
            history_chars: if config.uses_free_model() { HISTORY_CHARS } else { MODEST_HISTORY_CHARS },
            format: Endpoint::from_config(config).format,
            openrouter: config.api == ApiProvider::OpenRouter,
            memories: Vec::new(),
            first_memory: 0,
            visitor: None,
        }
    }

    /// Builds the `v1/responses` or `v1/chat/completions` payload.
    ///
    /// `history` must not include the current interaction, which is passed separately.
    pub fn build_payload(&self, history: &[ChatEntry], current: &ChatEntry) -> Value {
        let total = history.len();
        let oldest = total.saturating_sub(self.history_size as usize);
        let mut room = self.history_chars;
        let fitting = history[oldest..].iter().rev().take_while(|entry| {
            let size = self.format_entry(entry).len();
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        });
        let mut start = total - fitting.count();
        if start > oldest {
            start = start.next_multiple_of(HISTORY_STEP).min(total);
        }
        let mut recent_start = total.saturating_sub(RECENT_TURNS);
        if recent_start > HISTORY_STEP {
            recent_start = recent_start / HISTORY_STEP * HISTORY_STEP;
        }
        let recent_start = recent_start.max(start);

        let mut system =
            prompts::system_prompt(self.character, &self.preset, &self.pronouns, &self.language);
        // What stays the same comes first: services reuse their work on an unchanged start.
        if recent_start > start {
            system.push_str("\n\nConversation so far:\n");
            for entry in &history[start..recent_start] {
                system.push_str(&self.format_entry(entry));
                system.push('\n');
            }
        }
        if !self.memories.is_empty() {
            system.push_str(&format!("\n\n{} remembers about the user:\n", self.character.name()));
            for (i, fact) in self.memories.iter().enumerate() {
                system.push_str(&format!("{}. {fact}\n", self.first_memory + i + 1));
            }
        }
        if let Some(visitor) = self.visitor {
            system.push_str(&prompts::visit_prompt(self.character, visitor));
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

        let messages_key = match self.format {
            ApiFormat::Responses => "input",
            ApiFormat::ChatCompletions => "messages",
        };
        let mut payload = json!({ "model": self.model, messages_key: messages });
        if self.max_tokens > 0 {
            payload[self.format.token_key()] = json!(self.max_tokens);
        }
        if self.openrouter {
            // Nearly every free model thinks before answering, and thinking shares the
            // token limit with the reply: long thinking cut replies off mid-JSON.
            payload["reasoning"] = json!({ "effort": "low" });
        }
        if self.format == ApiFormat::ChatCompletions && self.model.starts_with("gemini") {
            payload["reasoning_effort"] = json!("low");
        }
        if self.visitor.is_some() {
            let (field, schema) = schema_field(self.format, self.character, self.visitor);
            payload[field] = schema;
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

/// Every model worth asking for a message, in order: one is only asked if the ones before
/// it failed or went silent.
///
/// Chat starts with the chosen model; free ones have the other free models behind them,
/// then Gemini and Groq if there are keys, then the spares.
pub fn routes(
    config: &Config,
    visitor: Option<Character>,
    memories: &[String],
    history: &[ChatEntry],
    current: &ChatEntry,
) -> Vec<(Endpoint, Value)> {
    let base = RequestContext {
        memories: memories.to_vec(),
        visitor,
        ..RequestContext::from_config(config)
    };
    let on_openrouter = config.api == ApiProvider::OpenRouter;
    let chosen = &config.model;
    let free = config.uses_free_model();
    let backups: &[&str] = if free { &FREE_CHAT } else { &[] };
    let route = |endpoint: Endpoint, model: &str| {
        let google = endpoint.url == GEMINI_URL;
        let groq = endpoint.url == GROQ_URL;
        let mut context = RequestContext {
            model: model.to_string(),
            format: endpoint.format,
            openrouter: on_openrouter && !google && !groq,
            ..base.clone()
        };
        if groq {
            context.max_tokens = GROQ_MAX_TOKENS;
            context.history_size = context.history_size.min(GROQ_HISTORY);
            let old = context.memories.len().saturating_sub(GROQ_MEMORIES);
            context.memories.drain(..old);
            context.first_memory = old;
        }
        let mut payload = context.build_payload(history, current);
        if groq {
            payload["reasoning_effort"] = json!("none");
        }
        (endpoint, payload)
    };

    let own = in_order(chosen, backups)
        .into_iter()
        .map(|model| route(Endpoint::from_config(config), model));
    // A paid or local chat model was chosen on purpose: it isn't swapped for Google's.
    let gemini = GEMINI_MODELS
        .into_iter()
        .filter(|_| free && !config.gemini_key.is_empty())
        .map(|model| route(Endpoint::gemini(config), model));
    let mut others: Vec<_> = gemini.collect();
    if free && !config.groq_key.is_empty() {
        others.push(route(Endpoint::groq(config), GROQ_MODEL));
    }
    let mut routes: Vec<_> = own.chain(others).collect();
    if free && *chosen != *FREE_SPARE {
        routes.push(route(Endpoint::from_config(config), FREE_SPARE));
    }
    if free {
        routes.push(route(Endpoint::from_config(config), FREE_ROUTER));
    }
    routes
}

/// The online services a message may go to.
pub fn services(config: &Config) -> Vec<Endpoint> {
    let own = (config.api != ApiProvider::Custom).then(|| Endpoint::from_config(config));
    let gemini = (!config.gemini_key.is_empty()).then(|| Endpoint::gemini(config));
    let groq = (!config.groq_key.is_empty()).then(|| Endpoint::groq(config));
    [own, gemini, groq].into_iter().flatten().collect()
}

/// The smallest request that shows whether `model` has room.
pub fn ping(model: &str, format: ApiFormat) -> Value {
    let messages_key = match format {
        ApiFormat::Responses => "input",
        ApiFormat::ChatCompletions => "messages",
    };
    json!({ "model": model, format.token_key(): 16,
        messages_key: [{ "role": "user", "content": "Reply with OK." }] })
}

/// `chosen`, then the others.
fn in_order<'a>(chosen: &'a str, others: &[&'a str]) -> Vec<&'a str> {
    let others = others.iter().copied().filter(|m| *m != chosen);
    std::iter::once(chosen).chain(others).collect()
}

/// Asks for the rest of a reply that broke off after `said`.
pub fn ask_to_continue(payload: &mut Value, format: ApiFormat, said: &ChatEntry) {
    let key = match format {
        ApiFormat::Responses => "input",
        ApiFormat::ChatCompletions => "messages",
    };
    if let Some(messages) = payload[key].as_array_mut() {
        messages.push(json!({ "role": "assistant", "content": response_json(said) }));
        messages.push(json!({ "role": "user", "content":
            "(The connection broke off in the middle of that reply. Carry on exactly where it \
             stopped, as if nothing had happened: the same JSON form, with only the \
             interactions that come next, up to the natural end. Repeat nothing.)" }));
    }
}

/// The payload field and value that ask `format` for structured output.
pub fn schema_field(
    format: ApiFormat,
    character: Character,
    visitor: Option<Character>,
) -> (&'static str, Value) {
    let mut reply = reply_format(character, visitor);
    match format {
        ApiFormat::Responses => ("text", json!({ "format": reply })),
        ApiFormat::ChatCompletions => {
            let schema = reply["schema"].take();
            (
                "response_format",
                json!({ "type": "json_schema", "json_schema": {
                    "name": reply["name"], "strict": reply["strict"], "schema": schema } }),
            )
        }
    }
}

/// The `text.format` that asks the API for a reply matching the prompt's JSON form
/// ("structured outputs"). Servers and models that can't do this get the same request
/// without it (see [`crate::ai::client`]); the prompt describes the form either way.
pub fn reply_format(character: Character, visitor: Option<Character>) -> Value {
    let profile = character.profile();
    let mut expressions = profile.expression_names();
    let mut poses = profile.pose_names();
    if let Some(visitor) = visitor {
        // Each name once: strict schemas refuse repeats.
        for (names, more) in [
            (&mut expressions, visitor.profile().expression_names()),
            (&mut poses, visitor.profile().pose_names()),
        ] {
            let new: Vec<_> = more.into_iter().filter(|n| !names.contains(n)).collect();
            names.extend(new);
        }
    }
    let mut interaction = json!({
        "type": "object",
        "properties": {
            "saying": { "type": "string" },
            "expression": { "type": "string", "enum": expressions },
            "pose": { "type": "string", "enum": poses },
            "new_x": { "type": "integer", "description": "-1 to stay, or 0-100" },
            "new_scale": { "type": "integer", "description": "-1 to keep the size, or 1-10" },
        },
        "required": ["saying", "expression", "pose", "new_x", "new_scale"],
        "additionalProperties": false,
    });
    if let Some(visitor) = visitor {
        interaction["properties"]["speaker"] =
            json!({ "type": "string", "enum": [character.name(), visitor.name()] });
        if let Some(required) = interaction["required"].as_array_mut() {
            required.push("speaker".into());
        }
    }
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
                "remember": { "type": "array", "items": { "type": "string" } },
                "forget": { "type": "array", "items": { "type": "integer" } },
            },
            "required": ["interactions", "style", "actions", "remember", "forget"],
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
            history_chars: HISTORY_CHARS,
            format: ApiFormat::Responses,
            openrouter: false,
            memories: Vec::new(),
            first_memory: 0,
            visitor: None,
        }
    }

    #[test]
    fn chat_completions_payload() {
        let mut c = ctx(4);
        c.format = ApiFormat::of("http://localhost:1234/v1/chat/completions/");
        c.openrouter = true;
        c.model = "x/y:free".into();
        c.max_tokens = 100;
        let payload = c.build_payload(&[], &user(1));
        assert_eq!(payload["messages"].as_array().unwrap().len(), 2);
        assert!(payload.get("input").is_none());
        assert_eq!(payload["max_tokens"], 100);
        assert_eq!(payload["reasoning"]["effort"], "low");

        let (key, value) = schema_field(ApiFormat::ChatCompletions, Character::Monika, None);
        assert_eq!(key, "response_format");
        assert_eq!(value["json_schema"]["name"], "character_reply");
        assert!(value["json_schema"]["schema"]["properties"]["interactions"].is_object());
    }

    #[test]
    fn asks_the_models_in_order() {
        let mut config = Config {
            api_key: "or".into(),
            ..Config::default()
        };
        let models = |config: &Config| -> Vec<String> {
            let routes = routes(config, None, &[], &[], &user(1));
            for (endpoint, payload) in &routes {
                // Each key only ever goes to its own service, with its own fields.
                let (key, direct) = match endpoint.url.as_str() {
                    GEMINI_URL => ("g", true),
                    GROQ_URL => ("q", true),
                    _ => ("or", false),
                };
                assert_eq!(endpoint.api_key, key);
                assert_eq!(payload.get("reasoning_effort").is_some(), direct);
                assert_eq!(payload.get("reasoning").is_some(), !direct);
            }
            let model = |(_, p): &(Endpoint, Value)| p["model"].as_str().unwrap().to_string();
            routes.iter().map(model).collect()
        };
        let spares = [FREE_SPARE, FREE_ROUTER].as_slice();
        assert_eq!(models(&config), [&FREE_CHAT, spares].concat());

        // Gemini backs up the free models.
        config.gemini_key = "g".into();
        assert_eq!(models(&config), [&FREE_CHAT, GEMINI_MODELS.as_slice(), spares].concat());

        // Groq is behind Gemini, with a small prompt.
        config.groq_key = "q".into();
        assert_eq!(models(&config)[5], GROQ_MODEL);
        let facts: Vec<String> = (1..=30).map(|i| format!("Fact {i}.")).collect();
        let routes = routes(&config, None, &facts, &[], &user(1));
        assert_eq!(routes[5].1["max_tokens"], GROQ_MAX_TOKENS);
        let system = routes[5].1["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("\n30. Fact 30.") && system.contains("\n11. Fact 11."));
        assert!(!system.contains("Fact 10."));

        // Another free model goes first; a paid one was chosen on purpose and stands alone.
        config.model = "x/y:free".into();
        assert_eq!(models(&config)[..2], ["x/y:free", FREE_CHAT[0]]);
        config.model = "openai/gpt".into();
        assert_eq!(models(&config), ["openai/gpt"]);
    }

    #[test]
    fn memories_are_numbered_in_the_prompt() {
        let mut c = ctx(4);
        c.memories = vec!["Likes tea.".into(), "Has a cat.".into()];
        let payload = c.build_payload(&[], &user(1));
        let system = payload["input"][0]["content"].as_str().unwrap();
        assert!(system.contains("Monika remembers about the user:\n1. Likes tea.\n2. Has a cat.\n"));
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
    fn a_long_history_moves_in_steps_and_stays_within_bounds() {
        // The older part is in the system prompt, which stays the same for a while.
        let system = |entries: usize| {
            let history: Vec<_> = (0..entries).map(user).collect();
            let payload = ctx(10_000).build_payload(&history, &user(99));
            payload["input"][0]["content"].as_str().unwrap().to_string()
        };
        assert!(system(30).contains("[t] a0\n") && system(30).contains("[t] a19\n"));
        assert!(!system(30).contains("[t] a20\n"));
        assert_eq!(system(26), system(45));
        assert_ne!(system(45), system(46));

        // Far too long: the oldest entries are left out, and the newest never.
        let long = |n: usize| ChatEntry::user_action(format!("a{n} {}", "x".repeat(5_000)));
        let history: Vec<_> = (0..100).map(long).collect();
        let text = ctx(10_000).build_payload(&history, &user(999)).to_string();
        assert!(text.len() < HISTORY_CHARS + 20_000);
        assert!(!text.contains(" a59 ") && text.contains(" a99 "));
        // Paid and local models get less.
        let paid = Config { model: "openai/gpt".into(), ..Config::default() };
        let text = RequestContext::from_config(&paid).build_payload(&history, &user(999));
        assert!(text.to_string().len() < MODEST_HISTORY_CHARS + 20_000);
    }

    #[test]
    fn reply_format_lists_the_characters_names() {
        let format = reply_format(Character::Monika, None);
        let item = &format["schema"]["properties"]["interactions"]["items"]["properties"];
        let expressions = item["expression"]["enum"].as_array().unwrap();
        assert!(expressions.contains(&json!("joyful")));
        let poses = item["pose"]["enum"].as_array().unwrap();
        assert!(poses.contains(&json!("one_hand_hip")));
    }

    #[test]
    fn a_visit_has_two_speakers() {
        let mut c = ctx(4);
        c.character = Character::Yuri;
        c.visitor = Some(Character::Natsuki);
        let payload = c.build_payload(&[], &user(1));
        let item = &payload["text"]["format"]["schema"]["properties"]["interactions"]["items"];
        assert_eq!(item["properties"]["speaker"]["enum"], json!(["Yuri", "Natsuki"]));
        assert!(item["required"].as_array().unwrap().contains(&json!("speaker")));
        let expressions = item["properties"]["expression"]["enum"].as_array().unwrap();
        assert!(expressions.contains(&json!("smartass")));
        assert_eq!(expressions.iter().filter(|e| **e == "smile").count(), 1);
        let system = payload["input"][0]["content"].as_str().unwrap();
        assert!(system.contains("Natsuki expressions: ["));
    }

    #[test]
    fn zero_history_size_sends_no_history() {
        let history: Vec<_> = (0..4).map(user).collect();
        let payload = ctx(0).build_payload(&history, &user(9));
        assert_eq!(payload["input"].as_array().unwrap().len(), 2);
    }
}
