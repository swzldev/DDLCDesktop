//! The DDLCDesktop install directory: reading what's installed, swapping in a new
//! package (with rollback), and relaunching the app.
//!
//! Applying an update moves every file it replaces into `.update-backup/` first, then
//! copies the new file in. If anything fails, the moved files are put back, so a failed
//! update leaves the old version intact. Moving (rather than overwriting) also works for
//! the updater's own executable while it is running, so no helper script is needed.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::manifest;
use crate::package::Package;
use crate::version::Version;

pub const APP_EXE: &str = if cfg!(windows) {
    "DDLCDesktop.exe"
} else {
    "DDLCDesktop"
};

const BACKUP_DIR: &str = ".update-backup";

/// Top-level names in the install directory that belong to the user, never replaced
/// even if a package ships them.
const USER_DATA: &[&str] = &["config.json", "log.txt", "data", BACKUP_DIR];

pub struct Install {
    dir: PathBuf,
}

impl Install {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The install directory to use when none is given: the updater's own folder when
    /// DDLCDesktop is installed there, otherwise the current directory (the app starts
    /// the updater from its install folder).
    pub fn locate() -> Self {
        let looks_installed =
            |dir: &Path| dir.join(APP_EXE).is_file() || dir.join(manifest::FILE_NAME).is_file();
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        let cwd = std::env::current_dir().ok();
        let dir = exe_dir
            .clone()
            .filter(|d| looks_installed(d))
            .or_else(|| cwd.filter(|d| looks_installed(d)))
            .or(exe_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(dir)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn app_exe(&self) -> PathBuf {
        self.dir.join(APP_EXE)
    }

    pub fn current_version(&self) -> Option<Version> {
        manifest::read_version(&self.dir)
    }

    /// Removes what a previous update couldn't (the old updater executable is still in
    /// use while it finishes).
    pub fn clean_leftovers(&self) {
        let _ = fs::remove_dir_all(self.dir.join(BACKUP_DIR));
    }

    pub fn is_app_running(&self) -> bool {
        is_locked(&self.app_exe())
    }

    /// Waits up to `timeout` for DDLCDesktop to exit, calling `waiting` once if it has to.
    pub fn wait_for_app_exit(&self, timeout: Duration, waiting: impl FnOnce()) -> Result<()> {
        if !self.is_app_running() {
            return Ok(());
        }
        waiting();
        let start = Instant::now();
        while self.is_app_running() {
            if start.elapsed() > timeout {
                bail!("DDLCDesktop is still running. Close it and try again.");
            }
            thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    /// Replaces the installed files with `package` and records `version`. On failure,
    /// everything already replaced is restored.
    pub fn apply(&self, package: &Package, version: &Version) -> Result<()> {
        let backup = self.dir.join(BACKUP_DIR);
        if backup.exists() {
            fs::remove_dir_all(&backup)
                .with_context(|| format!("Couldn't clear {}", backup.display()))?;
        }
        fs::create_dir_all(&self.dir)?;

        let mut journal = Vec::new();
        let result = package
            .files
            .iter()
            .filter(|rel| !is_user_data(rel))
            .try_for_each(|rel| self.replace(package, rel, &backup, &mut journal))
            .and_then(|()| {
                manifest::write_version(&self.dir, version)
                    .context("Couldn't record the new version in manifest.json")
            });

        match result {
            Ok(()) => {
                // The running updater's old exe is in here; it goes next time.
                let _ = fs::remove_dir_all(&backup);
                Ok(())
            }
            Err(e) => {
                self.roll_back(&journal, &backup);
                Err(e.context("The update failed and the previous version was restored"))
            }
        }
    }

    fn replace(
        &self,
        package: &Package,
        rel: &Path,
        backup: &Path,
        journal: &mut Vec<Replaced>,
    ) -> Result<()> {
        let target = self.dir.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let backed_up = if target.exists() {
            let saved = backup.join(rel);
            if let Some(parent) = saved.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(&target, &saved)
                .with_context(|| format!("Couldn't replace {} (is it in use?)", rel.display()))?;
            true
        } else {
            false
        };
        journal.push(Replaced {
            rel: rel.to_path_buf(),
            backed_up,
        });
        fs::copy(package.root.join(rel), &target)
            .with_context(|| format!("Couldn't install {}", rel.display()))?;
        Ok(())
    }

    fn roll_back(&self, journal: &[Replaced], backup: &Path) {
        for entry in journal.iter().rev() {
            let target = self.dir.join(&entry.rel);
            let _ = fs::remove_file(&target);
            if entry.backed_up {
                let _ = fs::rename(backup.join(&entry.rel), &target);
            }
        }
        let _ = fs::remove_dir_all(backup);
    }

    /// Starts DDLCDesktop, detached from this process.
    pub fn launch_app(&self) -> io::Result<()> {
        let mut cmd = Command::new(self.app_exe());
        cmd.current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::{
                CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
            };
            cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        cmd.spawn().map(|_| ())
    }
}

struct Replaced {
    rel: PathBuf,
    backed_up: bool,
}

fn is_user_data(rel: &Path) -> bool {
    match rel.components().next() {
        Some(Component::Normal(first)) => USER_DATA
            .iter()
            .any(|name| first.to_string_lossy().eq_ignore_ascii_case(name)),
        _ => true,
    }
}

/// Whether another process has the file open (a running executable is).
#[cfg(windows)]
fn is_locked(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    match fs::OpenOptions::new().write(true).share_mode(0).open(path) {
        Ok(_) => false,
        Err(e) => e.raw_os_error() == Some(ERROR_SHARING_VIOLATION),
    }
}

/// Unix lets a running executable be replaced, so there is nothing to wait for.
#[cfg(not(windows))]
fn is_locked(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(dir: &Path, files: &[(&str, &str)]) -> Package {
        let root = dir.join("pkg");
        for (rel, data) in files {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        Package {
            root,
            files: files.iter().map(|(rel, _)| PathBuf::from(rel)).collect(),
        }
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn applies_and_keeps_user_data() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("install");
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(dir.join(APP_EXE), "old").unwrap();
        fs::write(dir.join("config.json"), "mine").unwrap();
        fs::write(dir.join("data/chat.json"), "mine").unwrap();
        fs::write(dir.join("extra.txt"), "kept").unwrap();

        let pkg = package(
            tmp.path(),
            &[
                (APP_EXE, "new"),
                ("lib/a.dll", "a"),
                ("config.json", "theirs"),
                ("data/chat.json", "theirs"),
            ],
        );
        let install = Install::new(dir.clone());
        install.apply(&pkg, &Version::new(2, 2, 0)).unwrap();

        assert_eq!(read(dir.join(APP_EXE)), "new");
        assert_eq!(read(dir.join("lib/a.dll")), "a");
        assert_eq!(read(dir.join("config.json")), "mine");
        assert_eq!(read(dir.join("data/chat.json")), "mine");
        assert_eq!(read(dir.join("extra.txt")), "kept");
        assert_eq!(install.current_version(), Some(Version::new(2, 2, 0)));
        assert!(!dir.join(BACKUP_DIR).exists());
    }

    #[test]
    fn rolls_back_on_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("install");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(APP_EXE), "old").unwrap();
        fs::write(dir.join("manifest.json"), r#"{"version":"2.1.0"}"#).unwrap();

        // The second file is listed but missing from the package, so copying it fails.
        let mut pkg = package(tmp.path(), &[(APP_EXE, "new"), ("new.dll", "n")]);
        pkg.files.push(PathBuf::from("missing.dll"));
        let install = Install::new(dir.clone());
        assert!(install.apply(&pkg, &Version::new(2, 2, 0)).is_err());

        assert_eq!(read(dir.join(APP_EXE)), "old");
        assert!(!dir.join("new.dll").exists());
        assert!(!dir.join("missing.dll").exists());
        assert_eq!(install.current_version(), Some(Version::new(2, 1, 0)));
        assert!(!dir.join(BACKUP_DIR).exists());
    }

    #[test]
    fn user_data_paths() {
        assert!(is_user_data(Path::new("config.json")));
        assert!(is_user_data(Path::new("Data/x.json")));
        assert!(!is_user_data(Path::new("assets/config.json")));
        assert!(!is_user_data(Path::new(APP_EXE)));
    }
}
