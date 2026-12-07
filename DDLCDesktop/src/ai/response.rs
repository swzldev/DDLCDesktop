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
    /// Condensed form stored in the chat history.
    pub history_entry: ChatEntry,
}

/// Returns the API error message if the raw HTTP body is an error response.
pub fn api_error(body: &str) -> Option<String> {
    let value: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(e) => return Some(format!("Invalid JSON response from the API: {e}")),
    };
    match value.get("error") {
        None | Some(Value::Null) => None,
        Some(err) => Some(
            err.get("message")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| err.to_string()),
        ),
    }
}

/// Extracts the model's text from a `v1/responses` body:
/// `output[type == message].content[type == output_text].text`.
pub fn output_text(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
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

    let profile = character.profile();
    let mut lines = Vec::with_capacity(interactions.len());
    let mut sayings = Vec::new();
    let mut last_expression = "neutral".to_string();
    let mut last_pose = "neutral".to_string();

    for item in interactions {
        let saying = str_field(item, "saying").unwrap_or_default().to_string();
        let expression = str_field(item, "expression").unwrap_or_default();
        let pose = str_field(item, "pose")
            .or_else(|| str_field(item, "pose_left"))
            .unwrap_or("neutral");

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

        let new_x = int_field(item, "new_x");
        let new_scale = int_field(item, "new_scale");

        if !saying.is_empty() {
            sayings.push(saying.clone());
        }
        last_expression = if expression.is_empty() {
            "neutral"
        } else {
            expression
        }
        .to_string();
        last_pose = pose.to_string();

        lines.push(Line {
            saying,
            expression: profile.expression_code(expression).to_string(),
            pose_left: left.to_string(),
            pose_right: right.to_string(),
            new_x: (new_x != -1).then_some(new_x as i32),
            new_scale: (new_scale != -1).then_some(new_scale as i32),
            offer_discord: false,
        });
    }

    let raw_style = str_field(&root, "style").unwrap_or("normal").to_string();
    let style = if raw_style == "casual" {
        Style::Casual
    } else {
        Style::Normal
    };
    let actions: Vec<String> = root
        .get("actions")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();

    Ok(Reply {
        lines,
        style,
        history_entry: ChatEntry::CharacterResponse {
            timestamp: crate::util::timestamp_now(),
            sayings,
            expression: last_expression,
            pose: last_pose,
            style: raw_style,
            actions: actions.clone(),
        },
        actions,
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
    let Some(json) = extract_json(&text) else {
        return Ok(None);
    };
    Ok(parse_reply(json, character).ok())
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
         "style":"casual","actions":["Wave","Leave"]}
        ```"#;
        let reply = interpret(&body(text), Character::Monika).unwrap().unwrap();
        assert_eq!(reply.lines.len(), 1);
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
    fn garbage_content_requests_retry() {
        assert_eq!(interpret(&body("I am not JSON"), Character::Yuri), Ok(None));
        assert_eq!(interpret(&body("{\"nope\":1}"), Character::Yuri), Ok(None));
    }
}
