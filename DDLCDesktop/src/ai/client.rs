//! Asynchronous request execution.
//!
//! The original used a hand-rolled worker thread with a condition variable and six atomic
//! flags, which could deadlock into a permanent "thinking" state if a request was
//! cancelled at the wrong moment. Here each request is simply a task on a tokio runtime:
//!
//! * [`AiClient::send`] spawns the task and returns a [`PendingReply`] handle.
//! * The result arrives on a channel and the UI is woken via the [`Waker`].
//! * Dropping the handle aborts the task, which
//!   immediately aborts the in-flight HTTP request. A stale result can never arrive.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::Value;
use tokio::runtime::Runtime;
use tokio::task::AbortHandle;

use super::request::reply_format;
use super::response::{Reply, api_error, interpret};
use super::{AiError, Endpoint};
use crate::character::Character;
use crate::util::Waker;

/// Total attempts for a request whose content was unusable (API errors are not retried).
const MAX_ATTEMPTS: usize = 3;

pub struct AiClient {
    runtime: Runtime,
    pub(super) http: reqwest::Client,
    /// Endpoint + model pairs that rejected structured output (see [`post_reply`]).
    pub(super) no_schema: NoSchema,
    waker: Waker,
}

/// Endpoint + model pairs known not to accept a JSON schema, so later requests skip it.
pub(super) type NoSchema = Arc<Mutex<HashSet<String>>>;

/// The longest a reply may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

impl AiClient {
    pub fn new(waker: Waker) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("ai-client")
            .enable_all()
            .build()?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            // No read timeout: replies aren't streamed, so the server sends nothing until
            // the model has finished, which takes a while for local and thinking models.
            .timeout(REQUEST_TIMEOUT)
            .build()?;
        Ok(Self {
            runtime,
            http,
            no_schema: NoSchema::default(),
            waker,
        })
    }

    /// Starts a request in the background.
    pub fn send(&self, endpoint: Endpoint, payload: Value, character: Character) -> PendingReply {
        let http = self.http.clone();
        let no_schema = self.no_schema.clone();
        self.spawn(
            async move { run_request(&http, &no_schema, &endpoint, &payload, character).await },
            || Err(AiError::Transport("The request was interrupted.".into())),
        )
    }

    /// Runs `task` in the background; its result arrives through the returned handle.
    /// `interrupted` stands in for a result if the task ends without one.
    pub(super) fn spawn<T: Send + 'static>(
        &self,
        task: impl Future<Output = T> + Send + 'static,
        interrupted: fn() -> T,
    ) -> Pending<T> {
        let (tx, rx) = mpsc::channel();
        let waker = self.waker.clone();
        let task = self.runtime.spawn(async move {
            let result = task.await;
            // The receiver may already be gone if the request was cancelled.
            let _ = tx.send(result);
            waker();
        });
        Pending {
            rx,
            abort: task.abort_handle(),
            interrupted,
        }
    }
}

/// Handle to an in-flight request. Dropping it cancels the request.
pub struct Pending<T> {
    rx: mpsc::Receiver<T>,
    abort: AbortHandle,
    interrupted: fn() -> T,
}

pub type PendingReply = Pending<Result<Reply, AiError>>;

impl<T> Pending<T> {
    /// Non-blocking check for the result.
    pub fn poll(&self) -> Option<T> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some((self.interrupted)()),
        }
    }
}

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

async fn run_request(
    http: &reqwest::Client,
    no_schema: &NoSchema,
    endpoint: &Endpoint,
    payload: &Value,
    character: Character,
) -> Result<Reply, AiError> {
    if endpoint.url.is_empty() {
        return Err(AiError::Config("API endpoint not set".into()));
    }

    for attempt in 1..=MAX_ATTEMPTS {
        let body = post_reply(http, no_schema, endpoint, payload, character).await?;
        match interpret(&body, character) {
            Ok(Some(reply)) => return Ok(reply),
            Ok(None) => {
                log::warn!("Unusable AI response (attempt {attempt}/{MAX_ATTEMPTS})");
                log::debug!("Response was:\n{body}");
            }
            Err(e) => {
                log::error!("API returned an error: {e}");
                log::debug!("Response was:\n{body}");
                return Err(e);
            }
        }
    }
    Err(AiError::Unparseable)
}

/// Sends a reply request, asking for structured output (a JSON schema) where the server
/// and model accept it. If the server refuses the request with the schema but takes it
/// without, the pair is remembered and later requests go without it; the prompt then
/// describes the JSON on its own.
pub(super) async fn post_reply(
    http: &reqwest::Client,
    no_schema: &NoSchema,
    endpoint: &Endpoint,
    payload: &Value,
    character: Character,
) -> Result<String, AiError> {
    let key = format!("{} {}", endpoint.url, payload["model"]);
    let skip = no_schema.lock().map(|s| s.contains(&key)).unwrap_or(false);
    if skip {
        return post(http, endpoint, payload).await;
    }

    let mut with_schema = payload.clone();
    with_schema["text"] = serde_json::json!({ "format": reply_format(character) });
    let (status, body) = post_with_status(http, endpoint, &with_schema).await?;
    // Only a rejected request is worth repeating: 400 / 422 is how servers say they
    // don't support a parameter. Other errors (bad key, no credits) would fail again.
    let rejected = (status == 400 || status == 422) && api_error(&body).is_some();
    if !rejected {
        return Ok(body);
    }

    let (status, plain) = post_with_status(http, endpoint, payload).await?;
    if status.is_success() {
        log::info!(
            "Structured output isn't supported here ({}), using the prompt alone",
            api_error(&body).unwrap_or_default()
        );
        if let Ok(mut set) = no_schema.lock() {
            set.insert(key);
        }
    }
    Ok(plain)
}

pub(super) async fn post(
    http: &reqwest::Client,
    endpoint: &Endpoint,
    payload: &Value,
) -> Result<String, AiError> {
    post_with_status(http, endpoint, payload)
        .await
        .map(|(_, body)| body)
}

async fn post_with_status(
    http: &reqwest::Client,
    endpoint: &Endpoint,
    payload: &Value,
) -> Result<(reqwest::StatusCode, String), AiError> {
    let mut request = http
        .post(&endpoint.url)
        .header("X-Title", "DDLC Desktop")
        .header("HTTP-Referer", "https://github.com/swzldev/DDLCDesktop")
        .json(payload);
    // Local servers often need no key at all.
    if !endpoint.api_key.is_empty() {
        request = request.bearer_auth(&endpoint.api_key);
    }

    let response = request.send().await.map_err(transport_error)?;
    let status = response.status();
    // Error statuses still carry a JSON body with a useful message, so read it regardless.
    let body = response.text().await.map_err(transport_error)?;
    Ok((status, body))
}

pub(super) fn transport_error(e: reqwest::Error) -> AiError {
    log::error!("HTTP error: {e:?}");
    let message = if e.is_timeout() {
        format!(
            "The request timed out: the model took more than {} seconds to answer.",
            REQUEST_TIMEOUT.as_secs()
        )
    } else if e.is_connect() {
        "Could not connect to the API server.".to_string()
    } else if e.is_builder() {
        format!("Invalid API endpoint: {e}")
    } else {
        e.to_string()
    };
    AiError::Transport(message)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    use serde_json::json;

    use super::*;

    /// A one-thread HTTP server that answers 400 to requests carrying a JSON schema and
    /// `reply` to the rest. Returns its URL and a log of whether each request had one.
    fn server_without_schema_support(reply: &'static str) -> (String, Arc<Mutex<Vec<bool>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/responses", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request: Value = serde_json::from_slice(&body).unwrap();
                let schema = request.get("text").is_some();
                log.lock().unwrap().push(schema);
                let (status, body) = if schema {
                    (
                        "400 Bad Request",
                        r#"{"error":{"message":"text.format is not supported"}}"#,
                    )
                } else {
                    ("200 OK", reply)
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        (url, seen)
    }

    #[test]
    fn falls_back_to_the_prompt_when_the_schema_is_rejected() {
        let (url, seen) = server_without_schema_support(r#"{"output":[]}"#);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let http = reqwest::Client::new();
        let no_schema = NoSchema::default();
        let endpoint = Endpoint {
            url,
            api_key: String::new(),
        };
        let payload = json!({ "model": "m", "input": [] });
        let send = || {
            runtime.block_on(post_reply(
                &http,
                &no_schema,
                &endpoint,
                &payload,
                Character::Monika,
            ))
        };

        assert_eq!(send().unwrap(), r#"{"output":[]}"#);
        // Tried with the schema, then without; the second request skips it straight away.
        assert_eq!(send().unwrap(), r#"{"output":[]}"#);
        assert_eq!(*seen.lock().unwrap(), vec![true, false, false]);
    }
}
