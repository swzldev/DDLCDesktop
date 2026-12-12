//! Checking an API key or a model before it is saved.
//!
//! * A key is checked with the provider's cheapest authenticated request (OpenRouter's
//!   `/key`, OpenAI's `/models`, or `/models` next to a custom endpoint).
//! * A model is checked by sending it a real first message, exactly as the app would, and
//!   making sure the reply can be understood. That is the only way to know it works with
//!   DDLC Desktop: a model can exist and still not answer in the format the app needs.
//!
//! Each check runs on the [`AiClient`]'s runtime, like a normal request.

use serde_json::Value;

use super::client::{AiClient, Pending, post_reply, transport_error};
use super::response::{api_error, interpret};
use super::{AiError, Endpoint};
use crate::character::Character;
use crate::config::ApiProvider;

const OPENROUTER_KEY_URL: &str = "https://openrouter.ai/api/v1/key";

/// What a check found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    Valid,
    /// The server said no: saving it would only make every request fail.
    Invalid(String),
    /// The check itself didn't work (no connection, no way to check a custom server...).
    Unknown(String),
}

pub type PendingCheck = Pending<CheckOutcome>;

impl AiClient {
    /// Checks that `endpoint.api_key` is accepted by `provider`.
    pub fn check_key(&self, provider: ApiProvider, endpoint: Endpoint) -> PendingCheck {
        let http = self.http.clone();
        self.spawn(
            async move { run_key_check(&http, provider, &endpoint).await },
            || CheckOutcome::Unknown("The check was interrupted.".into()),
        )
    }

    /// Checks that the model in `payload` gives a usable reply. `payload` should be a real
    /// request, so the model is tested on what it will actually be asked.
    pub fn check_model(
        &self,
        provider: ApiProvider,
        endpoint: Endpoint,
        payload: Value,
        character: Character,
    ) -> PendingCheck {
        let http = self.http.clone();
        let no_schema = self.no_schema.clone();
        self.spawn(
            async move {
                if endpoint.url.is_empty() {
                    return CheckOutcome::Invalid("The API endpoint is not set.".into());
                }
                // A rejected key fails the request too; say so rather than blame the model.
                if let CheckOutcome::Invalid(_) = run_key_check(&http, provider, &endpoint).await {
                    return CheckOutcome::Invalid(
                        "The model couldn't be checked because the API key doesn't work. \
                         Set a working API key first."
                            .into(),
                    );
                }
                match post_reply(&http, &no_schema, &endpoint, &payload, character).await {
                    Ok(body) => model_outcome(&body, character),
                    Err(e) => CheckOutcome::Unknown(e.to_string()),
                }
            },
            || CheckOutcome::Unknown("The check was interrupted.".into()),
        )
    }
}

async fn run_key_check(
    http: &reqwest::Client,
    provider: ApiProvider,
    endpoint: &Endpoint,
) -> CheckOutcome {
    let Some(url) = key_check_url(provider, &endpoint.url) else {
        return CheckOutcome::Unknown(
            "This endpoint has no standard way to check an API key.".into(),
        );
    };
    let mut request = http.get(&url);
    if !endpoint.api_key.is_empty() {
        request = request.bearer_auth(&endpoint.api_key);
    }
    let response = match request.send().await {
        Ok(response) => response,
        Err(e) => return CheckOutcome::Unknown(transport_error(e).to_string()),
    };
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    key_outcome(status, &body)
}

/// Where to check a key, if there is a known place.
fn key_check_url(provider: ApiProvider, endpoint_url: &str) -> Option<String> {
    match provider {
        // OpenRouter's model list needs no key, so it can't tell a good key from a bad one.
        ApiProvider::OpenRouter => Some(OPENROUTER_KEY_URL.into()),
        // OpenAI-compatible servers list their models next to the responses endpoint.
        ApiProvider::OpenAi | ApiProvider::Custom => {
            let base = endpoint_url.trim().trim_end_matches('/');
            let base = base.strip_suffix("/responses")?;
            Some(format!("{base}/models"))
        }
    }
}

fn key_outcome(status: u16, body: &str) -> CheckOutcome {
    match status {
        200..=299 => CheckOutcome::Valid,
        401 | 403 => {
            let reason = api_error(body)
                .filter(|m| !m.starts_with("Invalid JSON"))
                .unwrap_or_else(|| "The API key was rejected.".into());
            CheckOutcome::Invalid(format!("This API key doesn't work: {reason}"))
        }
        _ => CheckOutcome::Unknown(format!("The server answered with status {status}.")),
    }
}

fn model_outcome(body: &str, character: Character) -> CheckOutcome {
    match interpret(body, character) {
        Ok(Some(_)) => CheckOutcome::Valid,
        Ok(None) | Err(AiError::Unparseable) => CheckOutcome::Invalid(
            "This model doesn't answer in a way DDLC Desktop can understand. \
             Try a different model."
                .into(),
        ),
        Err(e) => CheckOutcome::Invalid(format!("This model doesn't work: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn key_check_urls() {
        assert_eq!(
            key_check_url(
                ApiProvider::OpenRouter,
                "https://openrouter.ai/api/v1/responses"
            ),
            Some(OPENROUTER_KEY_URL.into())
        );
        assert_eq!(
            key_check_url(ApiProvider::OpenAi, "https://api.openai.com/v1/responses"),
            Some("https://api.openai.com/v1/models".into())
        );
        assert_eq!(
            key_check_url(ApiProvider::Custom, " http://localhost:1234/v1/responses/ "),
            Some("http://localhost:1234/v1/models".into())
        );
        assert_eq!(key_check_url(ApiProvider::Custom, "http://host/chat"), None);
    }

    #[test]
    fn key_outcomes() {
        assert_eq!(key_outcome(200, "{}"), CheckOutcome::Valid);
        assert_eq!(
            key_outcome(401, r#"{"error":{"message":"User not found.","code":401}}"#),
            CheckOutcome::Invalid("This API key doesn't work: User not found.".into())
        );
        assert_eq!(
            key_outcome(401, "Unauthorized"),
            CheckOutcome::Invalid("This API key doesn't work: The API key was rejected.".into())
        );
        assert!(matches!(key_outcome(500, ""), CheckOutcome::Unknown(_)));
    }

    #[test]
    fn model_outcomes() {
        let error = json!({ "error": { "message": "x is not a valid model ID" } }).to_string();
        assert_eq!(
            model_outcome(&error, Character::Monika),
            CheckOutcome::Invalid("This model doesn't work: x is not a valid model ID".into())
        );
        let prose = json!({ "output": [{ "type": "message",
            "content": [{ "type": "output_text", "text": "Hi there!" }] }] })
        .to_string();
        assert!(matches!(
            model_outcome(&prose, Character::Monika),
            CheckOutcome::Invalid(_)
        ));
        let good = json!({ "output": [{ "type": "message", "content": [{ "type": "output_text",
            "text": r#"{"interactions":[{"saying":"Hi!","expression":"a","pose":"neutral"}]}"# }] }] })
        .to_string();
        assert_eq!(model_outcome(&good, Character::Monika), CheckOutcome::Valid);
    }
}
