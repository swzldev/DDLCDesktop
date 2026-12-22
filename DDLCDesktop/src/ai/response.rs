//! Interpreting the model's output. Everything here is pure and unit-tested.

use serde_json::Value;

use super::AiError;
use crate::character::Character;
use crate::character::profile::DEFAULT_POSE;
use crate::history::ChatEntry;
use crate::story::Line;

/// Clothing style requested by the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Normal,
    Casual,
}

/// A successfully parsed reply.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub lines: Vec<Line>,
    pub style: Style,
    pub actions: Vec<String>,
    /// New lasting facts about the user, and the numbers of remembered ones to drop.
    pub remember: Vec<String>,
    pub forget: Vec<usize>,
    /// Condensed form stored in the chat history.
    pub history_entry: ChatEntry,
    /// It broke off before its end.
    pub cut_off: bool,
}

impl Reply {
    /// Adds the rest of a reply that broke off.
    pub fn continue_with(&mut self, rest: Reply) {
        self.lines.extend(rest.lines);
        self.style = rest.style;
        self.remember.extend(rest.remember);
        self.forget.extend(rest.forget);
        self.actions = rest.actions;
        self.cut_off = rest.cut_off;
        if let (
            ChatEntry::CharacterResponse { sayings, expression, pose, style, actions, .. },
            ChatEntry::CharacterResponse {
                sayings: more, expression: e, pose: p, style: s, actions: a, ..
            },
        ) = (&mut self.history_entry, rest.history_entry)
        {
            sayings.extend(more);
            (*expression, *pose, *style, *actions) = (e, p, s, a);
        }
    }
}

/// Returns the API error message if the raw HTTP body is an error response.
pub fn api_error(body: &str) -> Option<String> {
    let value: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(e) => return Some(format!("Invalid JSON response from the API: {e}")),
    };
    // Google wraps the error of a chat request in a list.
    let err = match value.get(0).unwrap_or(&value).get("error") {
        None | Some(Value::Null) => return None,
        Some(err) => err,
    };
    let mut message = err
        .get("message")
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or_else(|| err.to_string());
    // OpenRouter puts the real reason for "Provider returned error" (rate limit, outage,
    // unsupported parameter) in the metadata; without it the message says nothing.
    let meta = &err["metadata"];
    let provider = meta["provider_name"].as_str();
    let raw = match &meta["raw"] {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    };
    if provider.is_some() || raw.is_some() {
        let raw: String = raw.unwrap_or_default().chars().take(200).collect();
        message = format!("{message} ({}: {raw})", provider.unwrap_or("provider"));
        if let Some(code) = err.get("code").filter(|c| !c.is_null()) {
            message = format!("{message} [code {}]", code.to_string().trim_matches('"'));
        }
    }
    Some(message)
}

/// Extracts the model's text from a `v1/responses` body
/// (`output[type == message].content[type == output_text].text`) or a
/// `v1/chat/completions` body (`choices[0].message.content`).
pub fn output_text(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    if let Some(choice) = value.get("choices").and_then(|c| c.get(0)) {
        return match &choice["message"]["content"] {
            Value::String(s) => Some(s.clone()),
            // Some servers send content as a list of parts.
            Value::Array(parts) => Some(parts.iter().filter_map(|p| p["text"].as_str()).collect()),
            _ => None,
        };
    }
    value
        .get("output")?
        .as_array()?
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("message"))
        .filter_map(|item| item.get("content")?.as_array())
        .flatten()
        .find(|c| c.get("type").and_then(Value::as_str) == Some("output_text"))
        .and_then(|c| c.get("text")?.as_str())
        .map(String::from)
}

/// Whether the reply was cut off by the token limit.
pub fn truncated(body: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    value["status"] == "incomplete" || value["choices"][0]["finish_reason"] == "length"
}

/// The model that actually answered (it differs from the one asked for after a fallback).
pub fn answered_by(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    value["model"].as_str().map(String::from)
}

/// Rescues a reply cut off mid-JSON, or with a mistake in it: keeps every interaction that
/// can be read. Style and actions are lost; the sayings are what matter.
fn salvage(text: &str, character: Character) -> Option<Reply> {
    // The same way they were found while streaming, so it matches what was on screen.
    let interactions = InteractionScanner::default().feed(text);
    let json = serde_json::json!({ "interactions": interactions }).to_string();
    parse_reply(&json, character).ok().filter(|reply| !reply.lines.is_empty())
}

/// Strips anything (e.g. markdown code fences) around the outermost JSON object.
pub fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (end > start).then(|| &text[start..=end])
}

fn int_field(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
    .unwrap_or(-1)
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Most characters one textbox page holds: measured with the Aller font, ~190 characters
/// wrap to 3 lines, and a 4th line would run into the textbox buttons. The text scales
/// with the window, so this holds at every size.
pub const PAGE_CHARS: usize = 190;

fn item_pose(item: &Value) -> &str {
    str_field(item, "pose")
        .or_else(|| str_field(item, "pose_left"))
        .unwrap_or("neutral")
}

/// The visiting club member who says this one, if it isn't `character`.
fn item_visitor(item: &Value, character: Character) -> Option<Character> {
    let speaker = str_field(item, "speaker")?.trim().to_lowercase();
    Character::from_key(&speaker).filter(|&c| c != character)
}

/// The screen lines for one interaction object: one per page of its saying.
pub fn item_lines(item: &Value, character: Character) -> Vec<Line> {
    let visitor = item_visitor(item, character);
    let profile = visitor.unwrap_or(character).profile();
    let saying = str_field(item, "saying").unwrap_or_default();
    let expression = str_field(item, "expression").unwrap_or_default();
    let pose = item_pose(item);

    // The prompt asks for a single "pose"; older prompts used per-arm names.
    let (left, right) = profile.pose_codes(pose).unwrap_or_else(|| {
        let side = |key| {
            str_field(item, key)
                .and_then(|p| profile.pose_codes(p))
                .map(|(l, r)| if key == "pose_left" { l } else { r })
                .unwrap_or(DEFAULT_POSE)
        };
        (side("pose_left"), side("pose_right"))
    });
    // The window is hers: a visitor doesn't move it.
    let place = |key| if visitor.is_some() { -1 } else { int_field(item, key) };
    let new_x = place("new_x");
    let new_scale = place("new_scale");

    pages(saying, PAGE_CHARS)
        .into_iter()
        .enumerate()
        .map(|(i, page)| Line {
            saying: page,
            expression: profile.expression_code(expression).to_string(),
            pose_left: left.to_string(),
            pose_right: right.to_string(),
            // Move or resize once, on the first page.
            new_x: (i == 0 && new_x != -1).then_some(new_x as i32),
            new_scale: (i == 0 && new_scale != -1).then_some(new_scale as i32),
            offer_discord: false,
            speaker: visitor,
        })
        .collect()
}

/// Splits `text` into pages of at most `max` characters, between sentences where it can
/// and between words otherwise. Quoted speech stays quoted on every page.
pub fn pages(text: &str, max: usize) -> Vec<String> {
    if text.trim().contains('\n') {
        return verse_pages(text, max);
    }
    if text.chars().count() <= max {
        return vec![text.to_string()];
    }
    let quoted = text.len() >= 2 && text.starts_with('"') && text.ends_with('"');
    let (inner, max) = if quoted {
        (&text[1..text.len() - 1], max.saturating_sub(2).max(1))
    } else {
        (text, max)
    };

    // Words, each remembering whether a sentence ends with it.
    let words: Vec<&str> = inner.split_whitespace().collect();
    let len = |s: &str| s.chars().count();
    let mut out: Vec<String> = Vec::new();
    let mut page = String::new();
    // Where the last sentence ended in `page` (byte index), to break there if it fits.
    let mut sentence_end: Option<usize> = None;
    for word in words {
        // Repeats: the carried-over sentence plus this word may still not fit.
        while !page.is_empty() && len(&page) + 1 + len(word) > max {
            match sentence_end.filter(|&end| end < page.len()) {
                // Carry the unfinished sentence over to the next page.
                Some(end) => {
                    let rest = page[end..].trim_start().to_string();
                    page.truncate(end);
                    out.push(std::mem::take(&mut page));
                    page = rest;
                }
                None => out.push(std::mem::take(&mut page)),
            }
            sentence_end = None;
        }
        if !page.is_empty() {
            page.push(' ');
        }
        page.push_str(word);
        if word.ends_with(['.', '!', '?', '…']) || word.ends_with("...") {
            sentence_end = Some(page.len());
        }
    }
    if !page.is_empty() {
        out.push(page);
    }
    if quoted {
        out = out.into_iter().map(|p| format!("\"{p}\"")).collect();
    }
    out
}

/// [`pages`] for text with line breaks of its own, like a poem: at most three rows each.
fn verse_pages(text: &str, max: usize) -> Vec<String> {
    let row_chars = (max / 3).max(1);
    let text = text.trim();
    let quoted = text.len() >= 2 && text.starts_with('"') && text.ends_with('"');
    let inner = if quoted { &text[1..text.len() - 1] } else { text };
    let mut out: Vec<String> = Vec::new();
    let mut rows = 3; // So the first line starts a page.
    for line in inner.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let need = line.chars().count().div_ceil(row_chars);
        if need > 3 {
            out.extend(pages(line, max));
            rows = 3;
        } else if rows + need > 3 {
            out.push(line.to_string());
            rows = need;
        } else if let Some(page) = out.last_mut() {
            page.push('\n');
            page.push_str(line);
            rows += need;
        }
    }
    if quoted {
        out = out.into_iter().map(|page| format!("\"{page}\"")).collect();
    }
    out
}

/// Finds complete interaction objects in a reply that is still arriving, so each can be
/// shown before the rest has been written. Feed it the whole text so far each time.
#[derive(Debug, Default)]
pub struct InteractionScanner {
    /// Byte position up to which the text has been read; `None` until the array starts.
    pos: Option<usize>,
    depth: usize,
    start: usize,
    in_string: bool,
    escape: bool,
    done: bool,
}

impl InteractionScanner {
    /// Interaction objects completed since the last call.
    pub fn feed(&mut self, text: &str) -> Vec<Value> {
        let mut found = Vec::new();
        if self.done {
            return found;
        }
        if self.pos.is_none() {
            let Some(key) = text.find("\"interactions\"") else {
                return found;
            };
            let Some(open) = text[key..].find('[') else {
                return found;
            };
            self.pos = Some(key + open + 1);
        }
        let bytes = text.as_bytes();
        let mut i = self.pos.unwrap_or(0);
        // Quotes and braces are ASCII, so stepping through bytes is safe in UTF-8.
        while i < bytes.len() {
            let b = bytes[i];
            if self.in_string {
                if self.escape {
                    self.escape = false;
                } else if b == b'\\' {
                    self.escape = true;
                } else if b == b'"' {
                    self.in_string = false;
                }
            } else {
                match b {
                    b'"' => self.in_string = true,
                    b'{' => {
                        if self.depth == 0 {
                            self.start = i;
                        }
                        self.depth += 1;
                    }
                    b'}' if self.depth > 0 => {
                        self.depth -= 1;
                        if self.depth == 0
                            && let Ok(item) = serde_json::from_str(&text[self.start..=i])
                        {
                            found.push(item);
                        }
                    }
                    b']' if self.depth == 0 => {
                        self.done = true;
                        i += 1;
                        break;
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        self.pos = Some(i);
        found
    }
}

/// Parses the model's JSON into a [`Reply`]. Returns `Err` if the structure is unusable
/// (in which case the request is retried).
pub fn parse_reply(json_text: &str, character: Character) -> Result<Reply, AiError> {
    let root: Value = serde_json::from_str(json_text).map_err(|e| {
        log::warn!("JSON parsing error in AI response: {e}");
        AiError::Unparseable
    })?;
    let interactions = root
        .get("interactions")
        .and_then(Value::as_array)
        .ok_or(AiError::Unparseable)?;

    let mut lines = Vec::with_capacity(interactions.len());
    let mut sayings = Vec::new();
    let mut last_expression = "neutral".to_string();
    let mut last_pose = "neutral".to_string();

    for item in interactions {
        let saying = str_field(item, "saying").unwrap_or_default();
        let expression = str_field(item, "expression").unwrap_or_default();
        if !saying.is_empty() {
            // History keeps the whole saying; only the screen splits it into pages.
            sayings.push(match item_visitor(item, character) {
                Some(visitor) => format!("{visitor} says: {saying}"),
                None => saying.to_string(),
            });
        }
        lines.extend(item_lines(item, character));
        if item_visitor(item, character).is_some() {
            continue; // The history keeps her own looks.
        }
        last_expression = if expression.is_empty() {
            "neutral"
        } else {
            expression
        }
        .to_string();
        last_pose = item_pose(item).to_string();
    }

    let raw_style = str_field(&root, "style").unwrap_or("normal").to_string();
    let style = if raw_style == "casual" {
        Style::Casual
    } else {
        Style::Normal
    };
    let list = |key: &str| root.get(key).and_then(Value::as_array).into_iter().flatten();
    let strings = |key| list(key).filter_map(Value::as_str).map(String::from).collect();
    let actions: Vec<String> = strings("actions");
    let forget = list("forget").filter_map(|n| n.as_u64().map(|n| n as usize)).collect();

    Ok(Reply {
        lines,
        style,
        remember: strings("remember"),
        forget,
        history_entry: ChatEntry::CharacterResponse {
            timestamp: crate::util::timestamp_now(),
            sayings,
            expression: last_expression,
            pose: last_pose,
            style: raw_style,
            actions: actions.clone(),
        },
        actions,
        cut_off: false,
    })
}

/// Full pipeline from HTTP body to reply.
///
/// `Ok(None)` means the body was fine but the model's content was unusable (retry).
pub fn interpret(body: &str, character: Character) -> Result<Option<Reply>, AiError> {
    if let Some(err) = api_error(body) {
        return Err(AiError::Api(err));
    }
    let Some(text) = output_text(body) else {
        return Ok(None);
    };
    if let Some(reply) = extract_json(&text).and_then(|json| parse_reply(json, character).ok()) {
        return Ok(Some(reply));
    }
    let mut salvaged = salvage(&text, character);
    if let Some(reply) = &mut salvaged {
        reply.cut_off = true;
        log::warn!(
            "The reply was incomplete (token limit hit: {}); kept its complete interactions",
            truncated(body)
        );
    }
    Ok(salvaged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(text: &str) -> String {
        json!({
            "output": [
                { "type": "reasoning" },
                { "type": "message", "content": [{ "type": "output_text", "text": text }] }
            ]
        })
        .to_string()
    }

    #[test]
    fn parses_fenced_reply() {
        let text = r#"```json
        {"interactions":[{"saying":"\"Hi!\"","expression":"joyful","pose":"one_hand_hip","new_x":40,"new_scale":-1}],
         "style":"casual","actions":["Wave","Leave"],"remember":["Likes tea."],"forget":[2]}
        ```"#;
        let reply = interpret(&body(text), Character::Monika).unwrap().unwrap();
        assert_eq!(reply.lines.len(), 1);
        assert_eq!((reply.remember.as_slice(), reply.forget.as_slice()), (["Likes tea.".to_string()].as_slice(), [2].as_slice()));
        let line = &reply.lines[0];
        assert_eq!(line.expression, "k");
        assert_eq!(
            (line.pose_left.as_str(), line.pose_right.as_str()),
            ("1", "2")
        );
        assert_eq!(line.new_x, Some(40));
        assert_eq!(line.new_scale, None);
        assert_eq!(reply.style, Style::Casual);
        assert_eq!(reply.actions, vec!["Wave", "Leave"]);
    }

    #[test]
    fn api_errors_are_reported() {
        let err = interpret(r#"{"error":{"message":"No credits"}}"#, Character::Yuri);
        assert_eq!(err, Err(AiError::Api("No credits".into())));
    }

    #[test]
    fn openrouter_error_details_are_kept() {
        let body = json!({ "error": { "code": 429, "message": "Provider returned error",
            "metadata": { "provider_name": "Chutes", "raw": "rate-limited upstream" } } });
        assert_eq!(
            api_error(&body.to_string()).unwrap(),
            "Provider returned error (Chutes: rate-limited upstream) [code 429]"
        );
    }

    #[test]
    fn chat_completions_reply_is_read() {
        let text = r#"{"interactions":[{"saying":"Hi","expression":"joyful","pose":"neutral"}]}"#;
        let body = json!({ "model": "a/b", "choices": [{ "finish_reason": "stop",
            "message": { "role": "assistant", "content": text } }] })
        .to_string();
        assert!(interpret(&body, Character::Monika).unwrap().is_some());
        assert!(!truncated(&body));
        assert_eq!(answered_by(&body).as_deref(), Some("a/b"));
    }

    #[test]
    fn a_visitor_speaks_with_her_own_looks() {
        let reply = parse_reply(
            r#"{"interactions":[
                {"speaker":"Yuri","saying":"\"Oh.\"","expression":"nervous","pose":"turned_aside_playing_with_hair","new_x":20},
                {"speaker":"Natsuki","saying":"\"Hey!\"","expression":"smartass","pose":"hands_on_hips","new_x":20}
            ]}"#,
            Character::Yuri,
        )
        .unwrap();
        let [yuri, natsuki] = reply.lines.as_slice() else { panic!() };
        assert_eq!((yuri.speaker, yuri.pose_left.as_str(), yuri.new_x), (None, "3", Some(20)));
        assert_eq!(natsuki.speaker, Some(Character::Natsuki));
        assert_eq!((natsuki.expression.as_str(), natsuki.pose_left.as_str()), ("y", "2"));
        assert_eq!(natsuki.new_x, None, "the window is Yuri's");
        let ChatEntry::CharacterResponse { sayings, expression, .. } = &reply.history_entry else { panic!() };
        assert_eq!(sayings[1], "Natsuki says: \"Hey!\"");
        assert_eq!(expression, "nervous");
    }

    #[test]
    fn cut_off_reply_keeps_complete_interactions() {
        let text = r#"{"interactions":[
            {"saying":"One","expression":"joyful","pose":"neutral","new_x":-1,"new_scale":-1},
            {"saying":"Two } brace","expression":"smile","pose":"neutral","new_x":-1,"new_scale":-1},
            {"saying":"Thr"#;
        let reply = interpret(&body(text), Character::Monika).unwrap().unwrap();
        assert_eq!(reply.lines.len(), 2);
        assert_eq!(reply.lines[1].saying, "Two } brace");
        assert!(reply.cut_off);
        let mut reply = reply;
        let rest = r#"{"interactions":[{"saying":"Three","expression":"smile"}],"actions":["Wave"]}"#;
        reply.continue_with(parse_reply(rest, Character::Monika).unwrap());
        assert_eq!((reply.lines.len(), reply.cut_off), (3, false));
        assert_eq!(reply.actions, ["Wave"]);
        let ChatEntry::CharacterResponse { sayings, .. } = &reply.history_entry else { panic!() };
        assert_eq!(sayings.len(), 3);
        let cut = json!({ "status": "incomplete", "output": [] }).to_string();
        assert!(truncated(&cut));
    }

    #[test]
    fn a_broken_line_does_not_take_the_others_with_it() {
        let text = "{\"interactions\":[{\"saying\":\"One.\"},{\"saying\":\"T\nwo.\"},\
                    {\"saying\":\"Three.\"}],\"actions\":[]}";
        let reply = interpret(&body(text), Character::Yuri).unwrap().unwrap();
        let said: Vec<_> = reply.lines.iter().map(|line| line.saying.as_str()).collect();
        assert_eq!(said, ["One.", "Three."]);
    }

    #[test]
    fn long_sayings_become_pages() {
        let short = "\"Hi there.\"";
        assert_eq!(pages(short, 190), vec![short]);

        let speech = format!("\"{}\"", ["One two three four.", "Five six seven eight!"].join(" "));
        let split = pages(&speech, 25);
        assert_eq!(split, vec!["\"One two three four.\"", "\"Five six seven eight!\""]);

        // No sentence end in range: break between words; every page fits.
        let long = "word ".repeat(100);
        let split = pages(long.trim(), 30);
        assert!(split.iter().all(|p| p.chars().count() <= 30));
        assert_eq!(split.join(" "), long.trim());

        // A carried-over sentence that still doesn't fit gets its own page.
        let text = "Ab. cdefghij klmnop qrstuv wxyz";
        for p in pages(text, 12) {
            assert!(p.chars().count() <= 12, "{p:?}");
        }
    }

    #[test]
    fn long_saying_keeps_one_history_entry_and_moves_once() {
        let saying = format!("\"{}\"", "This is a fairly long sentence. ".repeat(12).trim());
        let text = json!({ "interactions": [{ "saying": saying, "expression": "joyful",
            "pose": "neutral", "new_x": 30, "new_scale": -1 }] })
        .to_string();
        let reply = interpret(&body(&text), Character::Monika).unwrap().unwrap();
        assert!(reply.lines.len() > 1);
        assert_eq!(reply.lines[0].new_x, Some(30));
        assert!(reply.lines[1..].iter().all(|l| l.new_x.is_none()));
        let ChatEntry::CharacterResponse { sayings, .. } = reply.history_entry else {
            panic!()
        };
        assert_eq!(sayings, vec![saying]);
    }

    #[test]
    fn scanner_yields_interactions_as_they_complete() {
        let full = r#"```json
{"interactions":[{"saying":"a } \" {","expression":"x"},{"saying":"b"}],"style":"normal"}"#;
        let mut scanner = InteractionScanner::default();
        let mut got = Vec::new();
        // Feed it one character at a time, like a stream.
        for end in 1..=full.len() {
            got.extend(scanner.feed(&full[..end]));
        }
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["saying"], "a } \" {");
        assert_eq!(got[1]["saying"], "b");
    }

    #[test]
    fn garbage_content_requests_retry() {
        assert_eq!(interpret(&body("I am not JSON"), Character::Yuri), Ok(None));
        assert_eq!(interpret(&body("{\"nope\":1}"), Character::Yuri), Ok(None));
    }

    #[test]
    fn verses_keep_their_lines_and_fit() {
        assert_eq!(pages("\"a\nb\n\nc\nd\"", 190), ["\"a\nb\nc\"", "\"d\""]);
        // A long line takes up more than one row.
        let long = "x".repeat(100);
        assert_eq!(pages(&format!("{long}\nb\nc"), 190), [format!("{long}\nb"), "c".into()]);
        assert_eq!(pages("one line\n", 190), ["one line\n"]);
    }
}
