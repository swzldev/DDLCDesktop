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

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::runtime::Runtime;
use tokio::task::{AbortHandle, JoinSet};

use serde_json::json;

use super::request::{
    FREE_ROUTER, GROQ_URL, ask_to_continue, ping, schema_field,
};
use super::response::{
    InteractionScanner, Reply, answered_by, api_error, interpret, item_lines, truncated,
};
use super::{AiError, Endpoint};
use crate::character::Character;
use crate::story::Line;
use crate::util::Waker;

/// Total attempts for a request whose content was unusable (API errors are not retried).
const MAX_ATTEMPTS: usize = 3;

pub struct AiClient {
    runtime: Runtime,
    pub(super) http: reqwest::Client,
    pub(super) learned: SharedLearned,
    waker: Waker,
}

/// What earlier requests found out about models, so later ones don't repeat the wait.
#[derive(Default)]
pub(super) struct Learned {
    /// Endpoint + model pairs that rejected structured output (see [`post_reply`]).
    no_schema: HashSet<String>,
    /// Models to leave out while there are others: until when, and how many times in a row
    /// they failed.
    resting: HashMap<String, (Instant, u32)>,
    /// The models in use and where they are, for [`watch_resting`].
    in_use: HashMap<String, Endpoint>,
    watching: bool,
    /// How long each model took to its first line, last time.
    pace: HashMap<String, Duration>,
    /// When the services were last connected to (see [`AiClient::warm_up`]).
    warmed_up: Option<Instant>,
}

pub(super) type SharedLearned = Arc<Mutex<Learned>>;

/// The longest a reply may take, which can be a long one. Models that hang are found by
/// their silence, not by this.
const REPLY_TIMEOUT: Duration = Duration::from_secs(1800);

/// How long a model may be silent when there is no other to ask.
pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// How long a model may write nothing before it counts as stuck.
const STALL_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 20 });

/// How long the models asked so far may take to say something before the next one is asked
/// as well. The first to speak wins, so a stuck model costs no more than this. Much
/// shorter would only double the number of requests.
const HEAD_START: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2000 });
/// The least a model gets, however quick it was last time.
const MIN_HEAD_START: Duration = Duration::from_millis(700);

/// How soon to look again while a model is writing its first line.
const WRITING_CHECK: Duration = Duration::from_millis(250);

/// A model beaten after this long is as good as stuck.
const SLOW: Duration = Duration::from_secs(8);

/// How long a model that went silent is left out when there are others.
const STALL_COOLDOWN: Duration = Duration::from_secs(600);

/// The same for a model without room, doubled each time in a row up to [`STALL_COOLDOWN`].
const BUSY_COOLDOWN: Duration = Duration::from_secs(60);

/// The same for one whose free requests for the day are used up.
const SPENT_COOLDOWN: Duration = Duration::from_secs(3600);

/// How often the list is gone through when every model is busy, and the pause in between
/// (longer each time). Places in a crowded free pool open up within seconds.
const ROUNDS: u32 = 4;
const ROUND_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 1500 });

/// How often another model is asked to finish a reply that broke off.
const CONTINUATIONS: usize = 3;

/// How long a reply may pause once it has begun.
const MID_REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// Pauses between the pings of models that are out, growing: after a while without
/// messages nobody is waiting for them any more.
const PING_PAUSES: [u64; 8] = [20, 30, 60, 60, 120, 120, 180, 180];
const PING_TIMEOUT: Duration = Duration::from_secs(10);

impl AiClient {
    pub fn new(waker: Waker) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("ai-client")
            .enable_all()
            .build()?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            // No read timeout: a thinking model can stream nothing for a while.
            .timeout(REPLY_TIMEOUT)
            // Setting up a connection takes a few round trips: keep them between messages.
            .pool_idle_timeout(Duration::from_secs(600))
            .tcp_keepalive(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            runtime,
            http,
            learned: SharedLearned::default(),
            waker,
        })
    }

    /// Starts a request in the background. Its lines arrive one by one through
    /// [`PendingReply::next_line`] while the reply is being written; the full reply
    /// (history entry, style, actions) arrives through [`PendingReply::poll`] at the end.
    ///
    /// `routes` are tried in order until one answers (see [`super::routes`]).
    pub fn send(
        &self,
        routes: Vec<(Endpoint, Value)>,
        character: Character,
    ) -> PendingReply {
        let http = self.http.clone();
        let learned = self.learned.clone();
        let (tx, lines) = mpsc::channel();
        let mut sink = LineSink {
            tx: Some(tx),
            waker: Some(self.waker.clone()),
            sent: 0,
            writing: None,
        };
        let result = self.spawn(
            async move {
                let mut result =
                    run_routes(&http, &learned, &routes, character, &mut sink, HEAD_START).await;
                if let Ok(reply) = &mut result {
                    finish(&http, &learned, &routes, character, &mut sink, reply).await;
                }
                // A model on its own is asked in any case.
                if routes.len() > 1 {
                    watch_resting(http, learned, &routes);
                }
                result
            },
            || Err(AiError::Transport("The request was interrupted.".into())),
        );
        PendingReply { result, lines }
    }

    /// Connects to `endpoints` ahead of a message, so it doesn't have to wait for that. No
    /// model is asked anything, so it costs nothing.
    pub fn warm_up(&self, endpoints: Vec<Endpoint>) {
        const PAUSE: Duration = Duration::from_secs(60);
        if let Ok(mut l) = self.learned.lock() {
            if l.warmed_up.is_some_and(|at| at.elapsed() < PAUSE) {
                return;
            }
            l.warmed_up = Some(Instant::now());
        }
        for endpoint in endpoints {
            let request = self.http.head(&endpoint.url).timeout(PING_TIMEOUT);
            self.runtime.spawn(async move {
                let _ = request.send().await;
            });
        }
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

/// An in-flight reply. Dropping it cancels the request.
pub struct PendingReply {
    result: Pending<Result<Reply, AiError>>,
    lines: mpsc::Receiver<Line>,
}

impl PendingReply {
    /// The next line streamed so far, if any.
    pub fn next_line(&self) -> Option<Line> {
        self.lines.try_recv().ok()
    }

    /// The finished reply. Every streamed line is in [`next_line`](Self::next_line)'s
    /// queue before this returns `Some`.
    pub fn poll(&self) -> Option<Result<Reply, AiError>> {
        self.result.poll()
    }
}

/// Where streamed lines go. Empty for checks, which only need the final reply.
pub(super) struct LineSink {
    tx: Option<mpsc::Sender<Line>>,
    waker: Option<Waker>,
    /// Lines handed out so far: once the user has seen some, the reply can't be retried.
    pub(super) sent: usize,
    /// Set once the model writes anything, before the first line is complete.
    writing: Option<Arc<AtomicBool>>,
}

impl LineSink {
    pub(super) fn none() -> Self {
        Self {
            tx: None,
            waker: None,
            sent: 0,
            writing: None,
        }
    }

    fn send(&mut self, line: Line) {
        self.sent += 1;
        if let Some(tx) = &self.tx {
            let _ = tx.send(line);
        }
        if let Some(waker) = &self.waker {
            waker();
        }
    }
}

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

/// The most a cut-off reply's token limit is raised to.
const MAX_TOKEN_LIMIT: u64 = 16000;

/// Whether `payload`'s model failed a moment ago.
fn asleep(learned: &SharedLearned, payload: &Value) -> bool {
    learned.lock().is_ok_and(|l| {
        let rest = payload["model"].as_str().and_then(|m| l.resting.get(m));
        rest.is_some_and(|(until, _)| Instant::now() < *until)
    })
}

/// Whether `payload`'s model is out for longer than a busy spell, such as for the day.
fn out_for_long(learned: &SharedLearned, payload: &Value) -> bool {
    learned.lock().is_ok_and(|l| {
        let rest = payload["model"].as_str().and_then(|m| l.resting.get(m));
        rest.is_some_and(|(until, _)| Instant::now() + STALL_COOLDOWN < *until)
    })
}

/// Leaves `payload`'s model out for a while after `error`, if waiting may help it.
fn rest(learned: &SharedLearned, payload: &Value, error: &AiError) {
    let (Ok(mut l), Some(model)) = (learned.lock(), payload["model"].as_str()) else {
        return;
    };
    let failures = l.resting.get(model).map_or(0, |(_, failures)| *failures);
    let time = match error {
        e if e.is_spent_for_today() => SPENT_COOLDOWN,
        AiError::Stalled => STALL_COOLDOWN,
        e if e.is_busy() => (BUSY_COOLDOWN * 2u32.pow(failures.min(4))).min(STALL_COOLDOWN),
        _ => return,
    };
    l.resting.insert(model.into(), (Instant::now() + time, failures + 1));
}

/// A model working on the reply.
struct Contender {
    route: usize,
    lines: mpsc::Receiver<Line>,
    started: Instant,
    writing: Arc<AtomicBool>,
    task: AbortHandle,
}

/// How long `payload`'s model gets before the next one is asked as well: about twice what it
/// took last time, but at most twice `usual`. One that is known to be slower gets the least.
fn head_start_for(learned: &SharedLearned, payload: &Value, usual: Duration) -> Duration {
    let least = MIN_HEAD_START.min(usual);
    let pace = learned.lock().ok().and_then(|l| l.pace.get(payload["model"].as_str()?).copied());
    match pace {
        None => usual,
        Some(pace) if pace > usual * 2 => least,
        Some(pace) => (pace * 2).clamp(least, usual * 2),
    }
}

/// Has the rest of a reply written that broke off, by whichever model answers first. What
/// was said stays, so the user only sees her talking on.
async fn finish(
    http: &reqwest::Client,
    learned: &SharedLearned,
    routes: &[(Endpoint, Value)],
    character: Character,
    sink: &mut LineSink,
    reply: &mut Reply,
) {
    for _ in 0..CONTINUATIONS {
        if !reply.cut_off {
            return;
        }
        log::info!("The reply broke off after {} lines; asking for the rest", reply.lines.len());
        let mut routes = routes.to_vec();
        for (endpoint, payload) in &mut routes {
            ask_to_continue(payload, endpoint.format, &reply.history_entry);
        }
        sink.sent = 0;
        match run_routes(http, learned, &routes, character, sink, HEAD_START).await {
            Ok(rest) => reply.continue_with(rest),
            Err(e) => {
                log::warn!("Nobody could finish the reply: {e}");
                return;
            }
        }
    }
}

/// Gets a reply from `routes` (one model each), in order of preference but without waiting
/// in line: the next model is asked as soon as one fails, or as well once the ones before
/// it have had `head_start`. The first to say a line wins and the others are cancelled. If
/// all are busy, the list is gone through again after a pause.
async fn run_routes(
    http: &reqwest::Client,
    learned: &SharedLearned,
    routes: &[(Endpoint, Value)],
    character: Character,
    sink: &mut LineSink,
    head_start: Duration,
) -> Result<Reply, AiError> {
    let nothing_awake = routes.iter().all(|(_, payload)| asleep(learned, payload));
    let patience = if routes.len() == 1 { REQUEST_TIMEOUT } else { STALL_TIMEOUT };
    // Services out of free requests for today: their other models are out as well.
    let mut spent: Vec<&str> = Vec::new();
    let mut last_error = AiError::Config("No AI service is set up".into());
    let mut round = 0;
    let mut waiting: VecDeque<usize> = (0..routes.len()).collect();
    // Routes to ask again in the next round.
    let mut busy: Vec<usize> = Vec::new();
    // Dropping this cancels whatever still runs in it.
    let mut tasks = JoinSet::new();
    let mut running: Vec<Contender> = Vec::new();
    let news = Arc::new(tokio::sync::Notify::new());
    let mut next_start = tokio::time::Instant::now();
    // The pause before a round: it isn't cut short by nobody running.
    let mut pausing = false;
    loop {
        // Somebody spoke: that's the one. Only its words count from here on.
        let spoke = running.iter().position(|c| match c.lines.try_recv() {
            Ok(line) => {
                sink.send(line);
                true
            }
            Err(_) => false,
        });
        if let Some(winner) = spoke {
            let winner = running.swap_remove(winner);
            for loser in running {
                loser.task.abort();
                note_beaten(learned, &routes[loser.route].1, loser.started.elapsed());
                if loser.started.elapsed() > SLOW {
                    rest(learned, &routes[loser.route].1, &AiError::Stalled);
                }
            }
            let model = &routes[winner.route].1;
            log::info!("{} spoke first, after {:.1?}", model["model"], winner.started.elapsed());
            note_pace(learned, model, winner.started.elapsed());
            wake_up(learned, model);
            loop {
                let finished = tokio::select! {
                    _ = news.notified() => None,
                    done = tasks.join_next() => Some(done),
                };
                winner.lines.try_iter().for_each(|line| sink.send(line));
                match finished {
                    Some(Some(Ok((route, result)))) if route == winner.route => {
                        return result;
                    }
                    Some(None) => return Err(last_error),
                    _ => {}
                }
            }
        }

        if waiting.is_empty() && !busy.is_empty() && round + 1 < ROUNDS {
            // Ask the busy ones again, even while a silent one is still being waited for.
            round += 1;
            busy.sort_unstable();
            waiting.extend(busy.drain(..));
            next_start = tokio::time::Instant::now() + ROUND_PAUSE * round;
            pausing = true;
        }
        let now = tokio::time::Instant::now();
        if now >= next_start || (running.is_empty() && !pausing) {
            pausing = false;
            // Someone is writing the first line already: no need for another.
            let writing = |c: &Contender| {
                c.writing.load(Ordering::Relaxed) && c.started.elapsed() < SLOW
            };
            if running.iter().any(writing) {
                next_start = now + WRITING_CHECK;
                continue;
            }
            let Some(route) = waiting.pop_front() else {
                if running.is_empty() {
                    break;
                }
                next_start = now + PING_TIMEOUT; // Nobody left to ask: just wait.
                continue;
            };
            let (endpoint, payload) = &routes[route];
            if spent.contains(&endpoint.url.as_str()) {
                continue;
            }
            // The slowest one, so not while asking the others again may be enough.
            let too_early = payload["model"] == FREE_ROUTER
                && round + 1 < ROUNDS
                && (!busy.is_empty() || !running.is_empty());
            if !nothing_awake && out_for_long(learned, payload) {
                continue; // Asking again a moment later won't help.
            }
            if too_early || (round == 0 && !nothing_awake && asleep(learned, payload)) {
                busy.push(route);
                continue;
            }
            let (tx, lines) = mpsc::channel();
            let news = news.clone();
            let writing = Arc::new(AtomicBool::new(false));
            let mut sink = LineSink {
                tx: Some(tx),
                waker: Some(Arc::new(move || news.notify_one())),
                sent: 0,
                writing: Some(writing.clone()),
            };
            next_start = now + head_start_for(learned, payload, head_start);
            let (http, learned) = (http.clone(), learned.clone());
            let (endpoint, payload) = (endpoint.clone(), payload.clone());
            let task = tasks.spawn(async move {
                let result = run_request(
                    &http, &learned, &endpoint, &payload, character, &mut sink, patience,
                );
                (route, result.await)
            });
            running.push(Contender {
                route,
                lines,
                started: Instant::now(),
                writing,
                task,
            });
            continue;
        }

        let done = tokio::select! {
            _ = news.notified() => continue,
            _ = tokio::time::sleep_until(next_start) => continue,
            Some(done) = tasks.join_next() => done,
        };
        let Ok((route, result)) = done else {
            return Err(AiError::Transport("The request was interrupted.".into()));
        };
        let Some(index) = running.iter().position(|c| c.route == route) else {
            continue;
        };
        let contender = running.swap_remove(index);
        contender.lines.try_iter().for_each(|line| sink.send(line));
        let (endpoint, payload) = &routes[route];
        let error = match result {
            Err(e) if sink.sent == 0 => e,
            // Answered, or lines are on screen and it's too late to start over.
            result => {
                wake_up(learned, payload);
                return result;
            }
        };
        log::warn!("{} didn't answer: {error}", payload["model"]);
        if error.to_string().contains("free-models-per-") {
            spent.push(&endpoint.url);
        }
        if error.is_busy() && error != AiError::Stalled {
            busy.push(route);
        }
        if !asleep(learned, payload) {
            rest(learned, payload, &error);
        }
        last_error = error;
        if !pausing {
            next_start = tokio::time::Instant::now(); // The next one's turn, at once.
        }
    }
    Err(last_error)
}

/// Remembers how long `payload`'s model took to its first line (or was given for it).
fn note_pace(learned: &SharedLearned, payload: &Value, time: Duration) {
    if let (Ok(mut l), Some(model)) = (learned.lock(), payload["model"].as_str()) {
        l.pace.insert(model.into(), time);
    }
}

/// Another model was quicker, `time` after this one was asked: it takes at least that long.
fn note_beaten(learned: &SharedLearned, payload: &Value, time: Duration) {
    if let (Ok(mut l), Some(model)) = (learned.lock(), payload["model"].as_str()) {
        // One it isn't known for says too little: it may only just have been asked.
        l.pace.entry(model.into()).and_modify(|pace| *pace = time.max(*pace));
        if time > SLOW {
            l.pace.insert(model.into(), time);
        }
    }
}

/// `payload`'s model works (again).
fn wake_up(learned: &SharedLearned, payload: &Value) {
    if let (Ok(mut l), Some(model)) = (learned.lock(), payload["model"].as_str()) {
        l.resting.remove(model);
    }
}

/// Pings the models of `routes` that are out until they are back, so the next message goes
/// straight to one that works. Models that work are never pinged: each answer counts
/// towards the daily limit.
fn watch_resting(http: reqwest::Client, learned: SharedLearned, routes: &[(Endpoint, Value)]) {
    if let Ok(mut l) = learned.lock() {
        for (endpoint, payload) in routes {
            if let Some(model) = payload["model"].as_str().filter(|m| *m != FREE_ROUTER) {
                l.in_use.insert(model.into(), endpoint.clone());
            }
        }
        if std::mem::replace(&mut l.watching, true) {
            return;
        }
    }
    tokio::spawn(async move {
        for pause in PING_PAUSES {
            tokio::time::sleep(Duration::from_secs(pause)).await;
            ping_resting(&http, &learned).await;
        }
        if let Ok(mut l) = learned.lock() {
            l.watching = false;
        }
    });
}

/// Pings every resting model at once and wakes up the ones that answer.
async fn ping_resting(http: &reqwest::Client, learned: &SharedLearned) {
    let resting: Vec<(String, Endpoint)> = learned.lock().map_or(Vec::new(), |l| {
        let out = |model: &String| l.resting.get(model).is_some_and(|(t, _)| Instant::now() < *t);
        // Two of Google's allow 20 requests a day: too few to spend on pings.
        let scarce = |model: &str| crate::config::GEMINI_MODELS[1..].contains(&model);
        let in_use = l.in_use.iter().filter(|(model, _)| out(model) && !scarce(model));
        in_use.map(|(model, endpoint)| (model.clone(), endpoint.clone())).collect()
    });
    let mut pings = JoinSet::new();
    for (model, endpoint) in resting {
        let request = http
            .post(&endpoint.url)
            .bearer_auth(&endpoint.api_key)
            .timeout(PING_TIMEOUT)
            .json(&ping(&model, endpoint.format));
        pings.spawn(async move {
            let response = request.send().await.ok()?;
            let ok = response.status().is_success();
            (ok && api_error(&response.text().await.ok()?).is_none()).then_some(model)
        });
    }
    while let Some(pinged) = pings.join_next().await {
        if let Ok(Some(model)) = pinged {
            log::info!("{model} is available again");
            wake_up(learned, &json!({ "model": model }));
        }
    }
}

/// Sends one request. `patience` is how long the model may write nothing.
pub(super) async fn run_request(
    http: &reqwest::Client,
    learned: &SharedLearned,
    endpoint: &Endpoint,
    payload: &Value,
    character: Character,
    sink: &mut LineSink,
    patience: Duration,
) -> Result<Reply, AiError> {
    if endpoint.url.is_empty() {
        return Err(AiError::Config("API endpoint not set".into()));
    }

    let mut payload = payload.clone();
    for attempt in 1..=MAX_ATTEMPTS {
        let body =
            post_reply(http, learned, endpoint, &payload, character, sink, patience).await?;
        match interpret(&body, character) {
            Ok(Some(reply)) => {
                if let Some(model) = answered_by(&body) {
                    log::info!("Reply from {model}");
                }
                return Ok(reply);
            }
            Ok(None) => {
                log::warn!("Unusable AI response (attempt {attempt}/{MAX_ATTEMPTS})");
                log::debug!("Response was:\n{body}");
                // A retry would show different lines after the ones already on screen.
                if sink.sent > 0 {
                    break;
                }
                // Repeating a cut-off request would only cut it off again.
                let key = endpoint.format.token_key();
                if let Some(limit) = payload[key].as_u64().filter(|_| truncated(&body)) {
                    let raised = (limit * 2).min(MAX_TOKEN_LIMIT);
                    log::info!("The reply hit the {limit}-token limit; retrying with {raised}");
                    payload[key] = raised.into();
                } else if patience < MID_REPLY_TIMEOUT {
                    break; // Others are waiting their turn: quicker than asking again.
                }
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
///
/// The reply is streamed: each finished line goes to `sink` as it arrives. The returned
/// body is a `chat/completions`-shaped JSON of the whole reply, whatever the format.
pub(super) async fn post_reply(
    http: &reqwest::Client,
    learned: &SharedLearned,
    endpoint: &Endpoint,
    payload: &Value,
    character: Character,
    sink: &mut LineSink,
    patience: Duration,
) -> Result<String, AiError> {
    let key = format!("{} {}", endpoint.url, payload["model"]);
    // Groq can't stream a reply that has to follow a schema.
    let skip = endpoint.url == GROQ_URL
        || learned.lock().is_ok_and(|l| l.no_schema.contains(&key));
    // A visit brings its own schema, for two speakers.
    let (field, usual) = schema_field(endpoint.format, character, None);
    let mut plain_payload = payload.clone();
    let own = plain_payload.as_object_mut().and_then(|p| p.remove(field));
    let payload = &plain_payload;
    if skip {
        return post(http, endpoint, payload, character, sink, patience)
            .await
            .map(|(_, body)| body);
    }

    let mut with_schema = payload.clone();
    with_schema[field] = own.unwrap_or(usual);
    let (status, body) = post(http, endpoint, &with_schema, character, sink, patience).await?;
    // Only a rejected request is worth repeating: 400 / 422 is how servers say they
    // don't support a parameter. Other errors (bad key, no credits) would fail again.
    let rejected = (status == 400 || status == 422) && api_error(&body).is_some();
    if !rejected {
        return Ok(body);
    }

    let (status, plain) = post(http, endpoint, payload, character, sink, patience).await?;
    if status.is_success() {
        log::info!(
            "Structured output isn't supported here ({}), using the prompt alone",
            api_error(&body).unwrap_or_default()
        );
        if let Ok(mut l) = learned.lock() {
            l.no_schema.insert(key);
        }
    }
    Ok(plain)
}

async fn post(
    http: &reqwest::Client,
    endpoint: &Endpoint,
    payload: &Value,
    character: Character,
    sink: &mut LineSink,
    patience: Duration,
) -> Result<(reqwest::StatusCode, String), AiError> {
    let mut payload = payload.clone();
    payload["stream"] = true.into();
    let mut request = http
        .post(&endpoint.url)
        .header("X-Title", "DDLC Desktop")
        .header("HTTP-Referer", "https://github.com/swzldev/DDLCDesktop")
        .json(&payload);
    // Local servers often need no key at all.
    if !endpoint.api_key.is_empty() {
        request = request.bearer_auth(&endpoint.api_key);
    }

    let mut deadline = tokio::time::Instant::now() + patience;
    // Even a model that keeps thinking has to start its answer at some point.
    let latest = tokio::time::Instant::now() + patience.max(REQUEST_TIMEOUT);
    let mut response = tokio::time::timeout_at(deadline, request.send())
        .await
        .map_err(|_| AiError::Stalled)?
        .map_err(transport_error)?;
    let status = response.status();
    let streamed = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    if !status.is_success() || !streamed {
        // Errors, and servers that ignore `stream`, answer with one JSON body.
        let body = response.text().await.map_err(transport_error)?;
        return Ok((status, body));
    }

    let mut reply = StreamedReply::new(character);
    let mut pending = Vec::new();
    loop {
        let Ok(chunk) = tokio::time::timeout_at(deadline, response.chunk()).await else {
            if sink.sent > 0 {
                log::warn!("The model went silent mid-reply; keeping what it said");
                break;
            }
            return Err(AiError::Stalled);
        };
        let chunk = match chunk {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            // Keep what was already shown rather than turn it into an error.
            Err(e) if sink.sent > 0 => {
                log::warn!("The reply stream broke off: {e}");
                break;
            }
            Err(e) => return Err(transport_error(e)),
        };
        pending.extend_from_slice(&chunk);
        let (written, thought) = (reply.text.len(), reply.thoughts);
        while let Some(end) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            reply.on_sse_line(&String::from_utf8_lossy(&line), sink);
        }
        // Keep-alives arrive from a stuck model too: only text and thinking count.
        if reply.text.len() > written {
            if let Some(writing) = &sink.writing {
                writing.store(true, Ordering::Relaxed);
            }
            // It has started: a pause now is no reason to cut it off mid-sentence.
            deadline = tokio::time::Instant::now() + patience.max(MID_REPLY_TIMEOUT);
        } else if reply.thoughts > thought {
            deadline = deadline.max((tokio::time::Instant::now() + patience).min(latest));
        }
    }
    // The last line may come without a line break.
    reply.on_sse_line(&String::from_utf8_lossy(&pending), sink);
    Ok((status, reply.into_body()))
}

/// A reply being assembled from server-sent events, in either API's format.
struct StreamedReply {
    character: Character,
    text: String,
    model: Option<String>,
    /// How many pieces of its thinking the model has streamed before the answer.
    thoughts: usize,
    /// Why the model stopped. `None` if the stream just ended.
    finish: Option<String>,
    /// Anything in the stream that isn't an event: Google breaks off with a bare error.
    stray: String,
    /// At least one whole interaction arrived.
    spoke: bool,
    error: Option<Value>,
    scanner: InteractionScanner,
}

impl StreamedReply {
    fn new(character: Character) -> Self {
        Self {
            character,
            text: String::new(),
            model: None,
            thoughts: 0,
            finish: None,
            stray: String::new(),
            spoke: false,
            error: None,
            scanner: InteractionScanner::default(),
        }
    }

    /// Handles one line of the event stream (`data: {...}`; comments and blanks skipped).
    fn on_sse_line(&mut self, line: &str, sink: &mut LineSink) {
        let Some(data) = line.trim().strip_prefix("data:") else {
            let known = [":", "event:", "id:", "retry:"];
            if !known.iter().any(|k| line.starts_with(k)) && self.stray.len() < 2000 {
                self.stray.push_str(line);
            }
            return;
        };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else {
            return; // "[DONE]" and keep-alives
        };
        self.on_event(&event);
        for item in self.scanner.feed(&self.text) {
            self.spoke = true;
            for line in item_lines(&item, self.character) {
                sink.send(line);
            }
        }
    }

    fn on_event(&mut self, event: &Value) {
        if let Some(error) = event.get("error").filter(|e| !e.is_null()) {
            self.error = Some(error.clone());
        }
        let kind = event["type"].as_str().unwrap_or_default();
        if kind == "error" {
            self.error = Some(event.clone());
        }
        if kind == "response.failed" {
            self.error = Some(event["response"]["error"].clone());
        }
        if self.model.is_none() {
            let model = event["model"].as_str().or(event["response"]["model"].as_str());
            self.model = model.map(String::from);
        }
        // chat/completions: choices[0].delta.content; responses: output_text.delta events
        let delta = event["choices"][0]["delta"]["content"].as_str().or_else(|| {
            (kind == "response.output_text.delta")
                .then(|| event["delta"].as_str())
                .flatten()
        });
        if let Some(delta) = delta {
            self.text.push_str(delta);
        }
        let chat = &event["choices"][0]["delta"];
        let thinks = |key: &str| chat[key].as_str().is_some_and(|thought| !thought.is_empty());
        if (kind.starts_with("response.reasoning") && kind.ends_with(".delta"))
            || thinks("reasoning")
            || thinks("reasoning_content")
        {
            self.thoughts += 1;
        }
        if let Some(reason) = event["choices"][0]["finish_reason"].as_str() {
            self.finish = Some(reason.to_string());
        }
        match event["response"]["status"].as_str() {
            Some("incomplete") => self.finish = Some("length".into()),
            Some("completed") => self.finish = Some("stop".into()),
            _ => {}
        }
    }

    /// The whole reply as one `chat/completions` body, for [`interpret`].
    fn into_body(mut self) -> String {
        if !self.stray.trim().is_empty() {
            log::warn!("The stream also had: {}", self.stray.trim());
            let stray: Value = serde_json::from_str(&self.stray).unwrap_or_default();
            let error = stray.get(0).unwrap_or(&stray).get("error").cloned();
            self.error = self.error.or(error);
        }
        match self.error {
            Some(error) if !self.spoke => json!({ "error": error }),
            error => {
                if let Some(error) = error {
                    log::warn!("The stream ended with an error after the reply: {error}");
                }
                let finish = self.finish.as_deref().unwrap_or("none");
                json!({ "model": self.model, "choices": [{ "finish_reason": finish,
                    "message": { "role": "assistant", "content": self.text } }] })
            }
        }
        .to_string()
    }
}

pub(super) fn transport_error(e: reqwest::Error) -> AiError {
    log::error!("HTTP error: {e:?}");
    let message = if e.is_timeout() {
        format!(
            "The request timed out: the model took more than {} seconds to answer.",
            REPLY_TIMEOUT.as_secs()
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
                let schema =
                    request.get("text").is_some() || request.get("response_format").is_some();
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

    /// A one-request HTTP server answering with `events` as a server-sent event stream.
    fn event_stream_server(events: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/chat/completions", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut stream = listener.incoming().next().unwrap().unwrap();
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
            assert_eq!(request["stream"], true);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(events.as_bytes()).unwrap();
        });
        url
    }

    #[test]
    fn streams_lines_as_they_arrive() {
        let reply = r#"{"interactions":[{"saying":"\"One.\"","expression":"joyful","pose":"neutral","new_x":-1,"new_scale":-1},{"saying":"Two","expression":"smile","pose":"neutral","new_x":-1,"new_scale":-1}],"style":"casual","actions":["Wave"]}"#;
        // Split the reply into small deltas, as a server would.
        let mut events = String::from(": OPENROUTER PROCESSING\n\n");
        let chars: Vec<char> = reply.chars().collect();
        for piece in chars.chunks(7) {
            let delta: String = piece.iter().collect();
            let event = json!({ "model": "m/x", "choices": [{ "delta": { "content": delta } }] });
            events.push_str(&format!("data: {event}\n\n"));
        }
        events.push_str("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n");

        let endpoint = Endpoint::new(event_stream_server(events), "");
        let (tx, rx) = mpsc::channel();
        let mut sink = LineSink {
            tx: Some(tx),
            waker: None,
            sent: 0,
            writing: None,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let learned = SharedLearned::default();
        // Pretend the schema was already refused, so exactly one request is made.
        learned.lock().unwrap().no_schema.insert(format!("{} \"m\"", endpoint.url));
        let payload = json!({ "model": "m", "messages": [] });
        let result = runtime.block_on(run_request(
            &reqwest::Client::new(),
            &learned,
            &endpoint,
            &payload,
            Character::Monika,
            &mut sink,
            REQUEST_TIMEOUT,
        ));

        let streamed: Vec<Line> = rx.try_iter().collect();
        assert_eq!(streamed.len(), 2);
        assert_eq!(streamed[0].saying, "\"One.\"");
        let reply = result.unwrap();
        assert_eq!(reply.lines, streamed);
        assert_eq!(reply.actions, vec!["Wave"]);
    }

    /// Answers each request by its model: "silent" gets only keep-alives, "broken"
    /// an error, "limited" the daily limit, anything else a reply. Logs the models.
    fn server_by_model() -> (String, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/responses", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            let mut held = Vec::new();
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
                log.lock().unwrap().push(request["model"].clone());
                let (kind, body) = match request["model"].as_str().unwrap() {
                    "silent" => ("text/event-stream", ": PROCESSING\n\n".to_string()),
                    "broken" => ("application/json", json!({"error":{"code":503,"message":"down"}}).to_string()),
                    // Free again at the second request.
                    "busy" if log.lock().unwrap().len() == 1 => ("application/json", json!({"error":{"code":429,"message":"busy","metadata":{"provider_name":"P","retry_after_seconds":1}}}).to_string()),
                    "crowded" | "packed" => ("application/json", json!({"error":{"code":429,"message":"full","metadata":{"provider_name":"P"}}}).to_string()),
                    "limited" => ("application/json", json!({"error":{"code":429,"message":"free-models-per-day"}}).to_string()),
                    model => ("application/json", json!({ "model": model, "output": [{ "type": "message", "content": [{ "type": "output_text",
                        "text": r#"{"interactions":[{"saying":"Hi","expression":"joyful","pose":"neutral"}],"style":"normal","actions":[]}"# }] }] }).to_string()),
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n{body}");
                stream.write_all(head.as_bytes()).unwrap();
                if kind == "text/event-stream" {
                    held.push(stream); // Never closed: the model hangs.
                }
            }
        });
        (url, seen)
    }

    #[test]
    fn moves_down_the_routes() {
        let (url, seen) = server_by_model();
        let other = url.replace("/v1/responses", "/v1/chat/completions");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let learned = SharedLearned::default();
        let send = |routes: &[(&str, &str)]| {
            seen.lock().unwrap().clear();
            let routes: Vec<_> = routes
                .iter()
                .map(|(url, model)| (Endpoint::new(*url, ""), json!({ "model": model })))
                .collect();
            let result = runtime.block_on(run_routes(
                &reqwest::Client::new(),
                &learned,
                &routes,
                Character::Monika,
                &mut LineSink::none(),
                HEAD_START,
            ));
            (result, seen.lock().unwrap().clone())
        };
        let (a, b) = (url.as_str(), other.as_str());

        // One model at a time, stopping at the first answer.
        let (result, seen) = send(&[(a, "broken"), (a, "good"), (a, "c")]);
        assert!(result.is_ok());
        assert_eq!(seen, ["broken", "good"]);

        // Out of free requests: that service's other models are skipped, not the other service.
        let (result, seen) = send(&[(a, "limited"), (a, "c"), (b, "good")]);
        assert!(result.is_ok());
        assert_eq!(seen, ["limited", "good"]);

        // When every model is busy, they are asked again.
        let (result, seen) = send(&[(a, "busy"), (a, "broken")]);
        assert!(result.is_ok());
        assert_eq!(seen, ["busy", "broken", "busy"]);

        // The slow free router only gets its turn in the last round.
        let (_, seen) = send(&[(a, "packed"), (a, FREE_ROUTER)]);
        assert_eq!(seen, ["packed", "packed", "packed", "packed", FREE_ROUTER]);

        // One that stays limited is left out for a while.
        let (_, seen) = send(&[(a, "crowded"), (a, "good")]);
        assert_eq!(seen, ["crowded", "good"]);
        let (_, seen) = send(&[(a, "crowded"), (a, "good")]);
        assert_eq!(seen, ["good"]);

        // A silent model isn't waited for: the next one gets asked as well, and wins.
        let start = Instant::now();
        let (result, seen) = send(&[(a, "silent"), (a, "good")]);
        assert!(result.is_ok());
        assert_eq!(seen, ["silent", "good"]);
        assert!(start.elapsed() < STALL_TIMEOUT);

        // Silent for good, it is left out of the next message.
        let (_, seen) = send(&[(a, "silent"), (a, "broken")]);
        assert_eq!(seen, ["silent", "broken"]);
        let (_, seen) = send(&[(a, "silent"), (a, "good")]);
        assert_eq!(seen, ["good"]);

        let (result, _) = send(&[(a, "broken"), (a, "broken")]);
        assert!(matches!(result, Err(AiError::Api(_))));
    }

    #[test]
    fn a_thinking_model_is_not_a_silent_one() {
        let think = [
            json!({ "type": "response.reasoning_text.delta", "delta": "Hm" }),
            json!({ "choices": [{ "delta": { "reasoning": "Hm" } }] }),
            json!({ "choices": [{ "delta": { "content": "", "reasoning_content": "Hm" } }] }),
        ];
        let answer = json!({ "choices": [{ "delta": { "content": r#"{"interactions":[{"saying":"Hi"}]}"# } }] });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/chat/completions", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut stream = listener.incoming().next().unwrap().unwrap();
            let _ = stream.read(&mut [0; 65536]).unwrap();
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            stream.write_all(head.as_bytes()).unwrap();
            // Longer than a silent model gets, with less than that between the pieces.
            for event in think {
                std::thread::sleep(STALL_TIMEOUT / 2);
                stream.write_all(format!("data: {event}\n\n").as_bytes()).unwrap();
            }
            stream.write_all(format!("data: {answer}\n\n").as_bytes()).unwrap();
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime.block_on(run_request(
            &reqwest::Client::new(),
            &SharedLearned::default(),
            &Endpoint::new(url, ""),
            &json!({ "model": "m", "messages": [] }),
            Character::Yuri,
            &mut LineSink::none(),
            STALL_TIMEOUT,
        ));
        assert_eq!(result.unwrap().lines[0].saying, "Hi");
    }

    #[test]
    fn a_broken_off_reply_is_finished_by_another_model() {
        let (url, _) = server_by_model();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let half = r#"{"interactions":[{"saying":"So,"},{"say"#;
        let body = json!({ "choices": [{ "message": { "content": half } }] }).to_string();
        let mut reply = interpret(&body, Character::Yuri).unwrap().unwrap();
        assert!(reply.cut_off);
        let payload = |model: &str| json!({ "model": model, "input": [] });
        let routes = ["broken", "good"].map(|m| (Endpoint::new(&url, ""), payload(m)));
        let (tx, rx) = mpsc::channel();
        let mut sink = LineSink { tx: Some(tx), sent: 1, ..LineSink::none() };
        runtime.block_on(finish(
            &reqwest::Client::new(),
            &SharedLearned::default(),
            &routes,
            Character::Yuri,
            &mut sink,
            &mut reply,
        ));
        let said: Vec<&str> = reply.lines.iter().map(|l| l.saying.as_str()).collect();
        assert_eq!(said, ["So,", "Hi"]);
        assert!(!reply.cut_off);
        assert!(rx.try_iter().count() <= 1);
    }

    #[test]
    fn quick_models_are_waited_for_less() {
        let learned = SharedLearned::default();
        let payload = json!({ "model": "m" });
        let usual = Duration::from_secs(2);
        let start = |pace: Option<u64>| {
            if let Some(ms) = pace {
                note_pace(&learned, &payload, Duration::from_millis(ms));
            }
            head_start_for(&learned, &payload, usual).as_millis()
        };
        assert_eq!(start(None), 2000);
        assert_eq!(start(Some(100)), 700);
        assert_eq!(start(Some(800)), 1600);
        assert_eq!(start(Some(3000)), 4000);
        assert_eq!(start(Some(9000)), 700, "known to be slow");
    }

    #[test]
    fn a_stream_that_breaks_off_says_why() {
        let partial = json!({ "choices": [{ "delta": { "content": "{\"interactions\": [" } }] });
        let feed = |lines: &[&str]| {
            let mut reply = StreamedReply::new(Character::Yuri);
            reply.on_sse_line(&format!("data: {partial}\n"), &mut LineSink::none());
            for line in lines {
                reply.on_sse_line(line, &mut LineSink::none());
            }
            reply.into_body()
        };
        // Google's bare error, in the middle of a reply.
        let body = feed(&["[{\n", "  \"error\": {\"code\": 503, \"message\": \"high demand\"}\n", "}]\n"]);
        let error = interpret(&body, Character::Yuri).unwrap_err();
        assert!(error.is_busy(), "{error}");
        // The model's own reason is kept, and a silent end isn't called a proper one.
        let end = r#"data: {"choices":[{"delta":{},"finish_reason":"content_filter"}]}"#;
        assert!(feed(&[end]).contains("content_filter"));
        assert!(feed(&[": keep-alive\n", "\n"]).contains(r#""finish_reason":"none""#));
    }

    #[test]
    fn a_ping_brings_a_model_back() {
        let (url, seen) = server_by_model();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let http = reqwest::Client::new();
        let learned = SharedLearned::default();
        let model = |name: &str| json!({ "model": name });
        for name in ["good", "crowded", "awake"] {
            learned.lock().unwrap().in_use.insert(name.into(), Endpoint::new(&url, ""));
        }
        rest(&learned, &model("good"), &AiError::Stalled);
        rest(&learned, &model("crowded"), &AiError::Stalled);
        runtime.block_on(ping_resting(&http, &learned));
        assert!(!asleep(&learned, &model("good")));
        assert!(asleep(&learned, &model("crowded")));
        let mut pinged = seen.lock().unwrap().clone();
        pinged.sort_by_key(Value::to_string);
        assert_eq!(pinged, ["crowded", "good"], "working models aren't bothered");
    }

    #[test]
    fn reads_responses_api_events() {
        let text = r#"{"interactions":[{"saying":"Hi","expression":"joyful","pose":"neutral"}],"style":"normal","actions":[]}"#;
        let (tx, rx) = mpsc::channel();
        let mut sink = LineSink {
            tx: Some(tx),
            waker: None,
            sent: 0,
            writing: None,
        };
        let mut reply = StreamedReply::new(Character::Monika);
        let created = json!({ "type": "response.created", "response": { "model": "z/glm" } });
        reply.on_sse_line(&format!("data: {created}"), &mut sink);
        reply.on_sse_line("event: response.output_text.delta", &mut sink);
        for half in [&text[..40], &text[40..]] {
            let event = json!({ "type": "response.output_text.delta", "delta": half });
            reply.on_sse_line(&format!("data: {event}\r"), &mut sink);
        }
        let done = json!({ "type": "response.completed", "response": { "status": "completed" } });
        reply.on_sse_line(&format!("data: {done}"), &mut sink);

        assert_eq!(rx.try_iter().count(), 1);
        let body = reply.into_body();
        assert_eq!(answered_by(&body).as_deref(), Some("z/glm"));
        assert!(!truncated(&body));
        assert!(interpret(&body, Character::Monika).unwrap().is_some());
    }

    #[test]
    fn falls_back_to_the_prompt_when_the_schema_is_rejected() {
        // The server ignores the path, so the same one stands in for both formats.
        for path in ["/v1/responses", "/v1/chat/completions"] {
            schema_fallback_on(path);
        }
    }

    fn schema_fallback_on(path: &str) {
        let (url, seen) = server_without_schema_support(r#"{"output":[]}"#);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let http = reqwest::Client::new();
        let learned = SharedLearned::default();
        let endpoint = Endpoint::new(url.replace("/v1/responses", path), "");
        let payload = json!({ "model": "m", "input": [] });
        let send = || {
            runtime.block_on(post_reply(
                &http,
                &learned,
                &endpoint,
                &payload,
                Character::Monika,
                &mut LineSink::none(),
                REQUEST_TIMEOUT,
            ))
        };

        assert_eq!(send().unwrap(), r#"{"output":[]}"#);
        // Tried with the schema, then without; the second request skips it straight away.
        assert_eq!(send().unwrap(), r#"{"output":[]}"#);
        assert_eq!(*seen.lock().unwrap(), vec![true, false, false]);
    }
}
