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

use super::client::{AiClient, REQUEST_TIMEOUT, LineSink, Pending, run_request, transport_error};
use super::response::api_error;
use super::{AiError, Endpoint, Reply};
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

    /// Asks OpenRouter how many free requests were made today, and how many are allowed.
    pub fn free_quota(&self, endpoint: Endpoint) -> Pending<Option<(u64, u64)>> {
        let http = self.http.clone();
        let ask = async move {
            let request = http.get(OPENROUTER_KEY_URL).bearer_auth(&endpoint.api_key);
            let body = request.send().await.ok()?.text().await.ok()?;
            parse_quota(&body)
        };
        self.spawn(ask, || None)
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
        let learned = self.learned.clone();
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
                // The same retries as a real conversation: one cut-off reply isn't a verdict.
                model_outcome(
                    run_request(&http, &learned, &endpoint, &payload, character, &mut LineSink::none(), REQUEST_TIMEOUT)
                        .await,
                )
            },
            || CheckOutcome::Unknown("The check was interrupted.".into()),
        )
    }
}

fn parse_quota(body: &str) -> Option<(u64, u64)> {
    let value: Value = serde_json::from_str(body).ok()?;
    let quota = &value["data"]["free_model_daily_requests"];
    Some((quota["used"].as_u64()?, quota["limit"].as_u64()?))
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
        // OpenAI-compatible servers list their models next to the reply endpoint.
        ApiProvider::OpenAi | ApiProvider::Custom => {
            let base = endpoint_url.trim().trim_end_matches('/');
            let base = base
                .strip_suffix("/responses")
                .or_else(|| base.strip_suffix("/chat/completions"))?;
            Some(format!("{base}/models"))
        }
    }
}

fn key_outcome(status: u16, body: &str) -> CheckOutcome {
    match status {
        200..=299 => CheckOutcome::Valid,
        // Google answers a bad key with 400.
        400 | 401 | 403 => {
            let reason = api_error(body)
                .filter(|m| !m.starts_with("Invalid JSON"))
                .unwrap_or_else(|| "The API key was rejected.".into());
            CheckOutcome::Invalid(format!("This API key doesn't work: {reason}"))
        }
        _ => CheckOutcome::Unknown(format!("The server answered with status {status}.")),
    }
}

fn model_outcome(result: Result<Reply, AiError>) -> CheckOutcome {
    match result {
        Ok(_) => CheckOutcome::Valid,
        Err(AiError::Unparseable) => CheckOutcome::Invalid(
            "This model doesn't answer in a way DDLC Desktop can understand. \
             Try a different model."
                .into(),
        ),
        // It exists, it's just busy: no reason to refuse it.
        Err(e) if e.is_rate_limit() => {
            CheckOutcome::Unknown("it's busy right now, but it may be fine.".into())
        }
        Err(e @ AiError::Api(_)) => CheckOutcome::Invalid(format!("This model doesn't work: {e}")),
        Err(e) => CheckOutcome::Unknown(e.to_string()),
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
        assert_eq!(
            key_check_url(ApiProvider::Custom, "http://localhost:1234/v1/chat/completions"),
            Some("http://localhost:1234/v1/models".into())
        );
        assert_eq!(key_check_url(ApiProvider::Custom, "http://host/chat"), None);
    }

    #[test]
    fn reads_the_daily_quota() {
        let body = r#"{"data":{"free_model_daily_requests":{"used":12,"limit":1000,"remaining":988}}}"#;
        assert_eq!(parse_quota(body), Some((12, 1000)));
        assert_eq!(parse_quota(r#"{"data":{}}"#), None);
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
        // Google's answers to a bad key, for its model list and for a chat request.
        let google = r#"{"error":{"code":400,"message":"Please pass a valid API key"}}"#;
        assert!(matches!(key_outcome(400, google), CheckOutcome::Invalid(m) if m.contains("valid API key")));
        assert!(api_error(&format!("[{google}]")).unwrap().contains("valid API key"));
        assert!(matches!(key_outcome(500, ""), CheckOutcome::Unknown(_)));
    }

    /// What `run_request` makes of a single body.
    fn outcome(body: &Value) -> CheckOutcome {
        let result = super::super::response::interpret(&body.to_string(), Character::Monika)
            .and_then(|reply| reply.ok_or(AiError::Unparseable));
        model_outcome(result)
    }

    #[test]
    fn model_outcomes() {
        let error = json!({ "error": { "message": "x is not a valid model ID" } });
        assert_eq!(
            outcome(&error),
            CheckOutcome::Invalid("This model doesn't work: x is not a valid model ID".into())
        );
        let prose = json!({ "output": [{ "type": "message",
            "content": [{ "type": "output_text", "text": "Hi there!" }] }] });
        assert!(matches!(outcome(&prose), CheckOutcome::Invalid(_)));
        let good = json!({ "output": [{ "type": "message", "content": [{ "type": "output_text",
            "text": r#"{"interactions":[{"saying":"Hi!","expression":"a","pose":"neutral"}]}"# }] }] });
        assert_eq!(outcome(&good), CheckOutcome::Valid);
        let busy = json!({ "error": { "code": 429, "message": "x is rate-limited",
            "metadata": { "provider_name": "P" } } });
        assert!(matches!(outcome(&busy), CheckOutcome::Unknown(_)));
        // A dropped connection says nothing about the model.
        assert!(matches!(
            model_outcome(Err(AiError::Transport("down".into()))),
            CheckOutcome::Unknown(_)
        ));
    }
}
