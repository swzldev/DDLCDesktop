//! Integration with the separate `Updater` executable.
//!
//! `Updater check` exits with code 1 when an update is available (0 = up to date,
//! anything else = the check failed). `Updater upgrade --restart` installs the latest
//! release once this app has exited, then starts it again. The check runs in the
//! background so it never blocks the UI.
//!
//! If an update stopped partway through (the updater was killed, the computer turned
//! off), the updater's journal is still in the install folder. At startup the app hands
//! over to `Updater recover --restart`, which puts the old files back and starts the app
//! again with one of the `--update-*` flags below, so the user can be told.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};

use crate::util::Waker;

pub struct Updater {
    exe: PathBuf,
    working_dir: PathBuf,
}

/// How an update check ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Available,
    /// GitHub turned the check away for making too many (it allows 60 an hour).
    RateLimited,
    /// The check couldn't be done; the reason, for showing to the user.
    Failed(String),
}

/// An update check running in the background.
pub struct UpdateCheck {
    rx: Receiver<CheckResult>,
}

impl UpdateCheck {
    /// `Some(result)` once the check has finished.
    pub fn poll(&self) -> Option<CheckResult> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(CheckResult::Failed(
                "The update check stopped unexpectedly.".into(),
            )),
        }
    }
}

/// Where release notes for every version are.
pub const RELEASES_URL: &str = "https://github.com/swzldev/DDLCDesktop/releases";

/// Passed by the updater after `recover`: the previous version was put back.
const RESTORED_FLAG: &str = "--update-restored";
/// Passed by the updater after `recover`: undoing the update failed.
const RECOVERY_FAILED_FLAG: &str = "--update-recovery-failed";

pub const RESTORED_MESSAGE: &str =
    "The last update didn't finish, so the previous version was restored.";
pub const RECOVERY_FAILED_MESSAGE: &str =
    "The last update didn't finish and couldn't be undone. Please reinstall DDLC Desktop.";

/// What the updater said about recovering an unfinished update, from this process's
/// command line.
pub fn recovery_notice(args: impl IntoIterator<Item = String>) -> Option<&'static str> {
    args.into_iter().find_map(|arg| match arg.as_str() {
        RESTORED_FLAG => Some(RESTORED_MESSAGE),
        RECOVERY_FAILED_FLAG => Some(RECOVERY_FAILED_MESSAGE),
        _ => None,
    })
}

/// Whether an update stopped partway through in `install_dir`: the updater's journal
/// (`.update-backup/journal`, see the updater's install.rs) is there and no updater has
/// it open.
pub fn update_interrupted(install_dir: &Path) -> bool {
    let journal = install_dir.join(".update-backup").join("journal");
    journal.is_file() && !in_use(&journal)
}

/// Whether another process has the file open (the updater does while installing).
#[cfg(windows)]
fn in_use(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    match std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(path)
    {
        Ok(_) => false,
        Err(e) => e.raw_os_error() == Some(ERROR_SHARING_VIOLATION),
    }
}

#[cfg(not(windows))]
fn in_use(_path: &Path) -> bool {
    false
}

impl Updater {
    pub fn new(exe: PathBuf, working_dir: PathBuf) -> Self {
        Self { exe, working_dir }
    }

    /// Starts `Updater recover --restart` in its own window (it may ask for
    /// administrator rights). This app must exit straight after.
    pub fn launch_recovery(&self) -> std::io::Result<()> {
        let mut cmd = self.command(&["recover", "--restart"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            cmd.creation_flags(CREATE_NEW_CONSOLE);
        }
        cmd.spawn().map(|_| ())
    }

    pub fn is_installed(&self) -> bool {
        self.exe.is_file()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.exe);
        cmd.args(args).current_dir(&self.working_dir);
        cmd
    }

    /// `args` plus `--prerelease` when pre-releases should be considered.
    fn release_command(&self, args: &[&str], prerelease: bool) -> Command {
        let mut cmd = self.command(args);
        if prerelease {
            cmd.arg("--prerelease");
        }
        cmd
    }

    pub fn check_async(&self, waker: Waker, prerelease: bool) -> UpdateCheck {
        let (tx, rx) = mpsc::channel();
        let mut cmd = self.release_command(&["check"], prerelease);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        std::thread::spawn(move || {
            let result = match cmd.output() {
                Ok(output) => match output.status.code() {
                    Some(0) => CheckResult::UpToDate,
                    Some(1) => CheckResult::Available,
                    // The updater's exit code for GitHub's rate limit (Updater/src/github.rs).
                    Some(3) => CheckResult::RateLimited,
                    _ => CheckResult::Failed(failure_reason(&output.stderr)),
                },
                Err(e) => CheckResult::Failed(format!("Couldn't run the updater: {e}")),
            };
            match &result {
                CheckResult::Failed(reason) => log::warn!("Update check failed: {reason}"),
                other => log::info!("Update check: {other:?}"),
            }
            let _ = tx.send(result);
            waker();
        });
        UpdateCheck { rx }
    }

    /// Launches the upgrade without waiting for it. This app must exit straight after:
    /// the updater waits for it to close, installs, then starts it again. On Windows it
    /// gets its own console window so the download progress (and any error) is visible.
    pub fn launch_upgrade(&self, prerelease: bool) -> std::io::Result<()> {
        let mut cmd = self.release_command(&["upgrade", "--restart"], prerelease);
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

/// The updater prints `Error: <reason>` on failure; returns that reason.
fn failure_reason(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("Error:"))
        .or_else(|| text.lines().rev().map(str::trim).find(|l| !l.is_empty()))
        .map(str::trim)
        .unwrap_or("");
    if line.is_empty() {
        "The updater gave no reason.".into()
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_recovery_flags() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(recovery_notice(args(&["app.exe"])), None);
        assert_eq!(
            recovery_notice(args(&["app.exe", "--update-restored"])),
            Some(RESTORED_MESSAGE)
        );
        assert_eq!(
            recovery_notice(args(&["app.exe", "--update-recovery-failed"])),
            Some(RECOVERY_FAILED_MESSAGE)
        );
    }

    #[test]
    fn spots_an_unfinished_update() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!update_interrupted(dir.path()));
        std::fs::create_dir_all(dir.path().join(".update-backup")).unwrap();
        std::fs::write(dir.path().join(".update-backup/journal"), "x").unwrap();
        assert!(update_interrupted(dir.path()));
    }

    #[test]
    fn reads_reason_from_updater_output() {
        assert_eq!(
            failure_reason(
                b"Checking...
Error: GitHub request failed: timed out
"
            ),
            "GitHub request failed: timed out"
        );
        assert_eq!(
            failure_reason(
                b"something broke
"
            ),
            "something broke"
        );
        assert_eq!(failure_reason(b""), "The updater gave no reason.");
    }
}
