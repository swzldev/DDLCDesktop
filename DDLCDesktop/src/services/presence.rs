//! Discord Rich Presence.
//!
//! Talks to the local Discord client over IPC (no proprietary SDK DLL required). All IPC
//! happens on a dedicated thread, because connecting can block; the UI only ever sends
//! the *desired* presence and never waits.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use discord_rich_presence::activity::{Activity, ActivityType, Assets, Timestamps};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};

const APPLICATION_ID: &str = "1480639216869441758";
/// How often to retry connecting while Discord isn't running.
const RECONNECT_INTERVAL: Duration = Duration::from_secs(20);
const REFRESH_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceState {
    pub status: String,
    /// Unix timestamp shown as "elapsed".
    pub start_time: i64,
}

enum Command {
    Set(Option<PresenceState>),
    Shutdown,
}

pub struct PresenceService {
    tx: Sender<Command>,
    thread: Option<JoinHandle<()>>,
    current: Option<PresenceState>,
}

impl PresenceService {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("discord-presence".into())
            .spawn(move || worker(rx))
            .ok();
        Self {
            tx,
            thread,
            current: None,
        }
    }

    /// Sets (or with `None`, clears) the presence. Duplicate updates are skipped.
    pub fn set(&mut self, state: Option<PresenceState>) {
        if self.current != state {
            self.current = state.clone();
            let _ = self.tx.send(Command::Set(state));
        }
    }
}

impl Drop for PresenceService {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn worker(rx: mpsc::Receiver<Command>) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut desired: Option<PresenceState> = None;
    // Whether `desired` has been delivered to Discord.
    let mut synced = true;

    loop {
        let wait = match (synced, &desired) {
            (false, _) => RECONNECT_INTERVAL,
            // Sending it again is how a restarted Discord is noticed.
            (true, Some(_)) => REFRESH_INTERVAL,
            (true, None) => Duration::MAX,
        };
        match rx.recv_timeout(wait) {
            Ok(Command::Set(state)) => {
                desired = state;
            }
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }

        synced = match &desired {
            None => {
                if let Some(mut c) = client.take() {
                    let _ = c.clear_activity();
                    let _ = c.close();
                }
                true
            }
            Some(state) => push(&mut client, state),
        };
    }

    if let Some(mut c) = client {
        let _ = c.close();
    }
}

/// Connects if needed and sends the activity. Returns whether it succeeded.
fn push(client: &mut Option<DiscordIpcClient>, state: &PresenceState) -> bool {
    if client.is_none() {
        let mut c = DiscordIpcClient::new(APPLICATION_ID);
        match c.connect() {
            Ok(()) => *client = Some(c),
            Err(e) => {
                log::debug!("[Discord RPC] Not connected (is Discord running?): {e}");
                return false;
            }
        }
    }
    let Some(c) = client.as_mut() else {
        return false;
    };

    let status = if state.status.len() < 2 {
        "Idle"
    } else {
        &state.status
    };
    let activity = Activity::new()
        .name("DDLC Desktop")
        .state(status)
        .activity_type(ActivityType::Playing)
        .assets(Assets::new().large_image("generic"))
        .timestamps(Timestamps::new().start(state.start_time));

    log::info!("[Discord RPC] Updating activity with status: {status}");
    match c.set_activity(activity) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("[Discord RPC] Failed to update activity: {e}");
            // The pipe is probably dead (Discord restarted); reconnect next time.
            *client = None;
            false
        }
    }
}
