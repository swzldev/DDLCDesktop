//! Integration with the separate `Updater` executable.
//!
//! `Updater check` exits with code 1 when an update is available (0 = up to date,
//! anything else = the check failed). `Updater upgrade --restart` installs the latest
//! release once this app has exited, then starts it again. The check runs in the
//! background so it never blocks the UI.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};

use crate::util::Waker;

pub struct Updater {
    exe: PathBuf,
    working_dir: PathBuf,
}

/// Result of an in-progress update check.
pub struct UpdateCheck {
    rx: Receiver<bool>,
}

impl UpdateCheck {
    /// `Some(available)` once the check has finished.
    pub fn poll(&self) -> Option<bool> {
        match self.rx.try_recv() {
            Ok(available) => Some(available),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(false),
        }
    }
}

impl Updater {
    pub fn new(exe: PathBuf, working_dir: PathBuf) -> Self {
        Self { exe, working_dir }
    }

    pub fn is_installed(&self) -> bool {
        self.exe.is_file()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.exe);
        cmd.args(args).current_dir(&self.working_dir);
        cmd
    }

    pub fn check_async(&self, waker: Waker) -> UpdateCheck {
        let (tx, rx) = mpsc::channel();
        let mut cmd = self.command(&["check"]);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        std::thread::spawn(move || {
            let available = match cmd.status() {
                Ok(status) => status.code() == Some(1),
                Err(e) => {
                    log::warn!("Failed to run update check: {e}");
                    false
                }
            };
            log::info!("Update available: {available}");
            let _ = tx.send(available);
            waker();
        });
        UpdateCheck { rx }
    }

    /// Launches the upgrade without waiting for it. This app must exit straight after:
    /// the updater waits for it to close, installs, then starts it again. On Windows it
    /// gets its own console window so the download progress (and any error) is visible.
    pub fn launch_upgrade(&self) -> std::io::Result<()> {
        let mut cmd = self.command(&["upgrade", "--restart"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            cmd.creation_flags(CREATE_NEW_CONSOLE);
        }
        #[cfg(not(windows))]
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn().map(|_| ())
    }
}
