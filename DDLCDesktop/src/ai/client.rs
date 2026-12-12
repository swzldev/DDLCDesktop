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

use std::sync::mpsc;
use std::time::Duration;

use serde_json::Value;
use tokio::runtime::Runtime;
use tokio::task::AbortHandle;

use super::response::{Reply, interpret};
use super::{AiError, Endpoint};
use crate::character::Character;
use crate::util::Waker;

/// Total attempts for a request whose content was unusable (API errors are not retried).
const MAX_ATTEMPTS: usize = 3;

pub struct AiClient {
    runtime: Runtime,
    pub(super) http: reqwest::Client,
    waker: Waker,
}

impl AiClient {
    pub fn new(waker: Waker) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("ai-client")
            .enable_all()
            .build()?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(180))
            // Abort if the server stalls for this long mid-response.
            .read_timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            runtime,
            http,
            waker,
        })
    }

    /// Starts a request in the background.
    pub fn send(&self, endpoint: Endpoint, payload: Value, character: Character) -> PendingReply {
        let http = self.http.clone();
        self.spawn(
            async move { run_request(&http, &endpoint, &payload, character).await },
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
    endpoint: &Endpoint,
    payload: &Value,
    character: Character,
) -> Result<Reply, AiError> {
    if endpoint.url.is_empty() {
        return Err(AiError::Config("API endpoint not set".into()));
    }

    for attempt in 1..=MAX_ATTEMPTS {
        let body = post(http, endpoint, payload).await?;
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

pub(super) async fn post(
    http: &reqwest::Client,
    endpoint: &Endpoint,
    payload: &Value,
) -> Result<String, AiError> {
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
    // Error statuses still carry a JSON body with a useful message, so read it regardless.
    response.text().await.map_err(transport_error)
}

pub(super) fn transport_error(e: reqwest::Error) -> AiError {
    log::error!("HTTP error: {e:?}");
    let message = if e.is_timeout() {
        "The request timed out.".to_string()
    } else if e.is_connect() {
        "Could not connect to the API server.".to_string()
    } else if e.is_builder() {
        format!("Invalid API endpoint: {e}")
    } else {
        e.to_string()
    };
    AiError::Transport(message)
}
