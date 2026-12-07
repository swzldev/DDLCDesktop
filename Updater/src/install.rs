//! The DDLCDesktop install directory: reading what's installed, swapping in a new
//! package (with rollback), and relaunching the app.
//!
//! Applying an update happens in two steps, both inside `.update-backup/`:
//!
//! 1. Every new file is copied into `new/`. This is the slow part, and nothing installed
//!    changes, so stopping here leaves the old version as it was.
//! 2. Each file is swapped in with two renames: the installed file into `old/`, the new
//!    one into its place. Before each swap, a line goes into `journal`.
//!
//! If a step fails, the swapped files are put back. If the updater is killed or the
//! computer turns off during step 2, the journal is left behind; [`Install::recover`]
//! reads it and puts the old files back (DDLCDesktop runs it at its next start).
//! Deleting the journal is what makes an update final.
//!
//! Moving (rather than overwriting) also works for the updater's own executable while
//! it is running, so no helper script is needed.

use std::fs::{self, File};
use std::io::{self, Write};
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
/// Inside the backup folder: the update's record of what it has swapped so far. The app
/// looks for it too (`services/updater.rs`), so keep the name in step.
const JOURNAL: &str = "journal";
const JOURNAL_HEADER: &str = "DDLCDesktop update journal 1";
/// Inside the backup folder: new files waiting to be swapped in.
const NEW: &str = "new";
/// Inside the backup folder: the installed files that were swapped out.
const OLD: &str = "old";
/// Inside the backup folder: files moved out of the way while restoring (a running
/// executable can be moved but not deleted).
const DISCARDED: &str = "discarded";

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

    fn backup_dir(&self) -> PathBuf {
        self.dir.join(BACKUP_DIR)
    }

    fn journal_path(&self) -> PathBuf {
        self.backup_dir().join(JOURNAL)
    }

    /// Removes what a previous update couldn't (the old updater executable is still in
    /// use while it finishes). Leaves an unfinished update alone: its backup is needed to
    /// undo it.
    pub fn clean_leftovers(&self) {
        if !self.was_interrupted() {
            let _ = fs::remove_dir_all(self.backup_dir());
        }
    }

    /// Whether an update stopped partway through and hasn't been undone yet.
    pub fn was_interrupted(&self) -> bool {
        self.journal_path().is_file()
    }

    /// Undoes an update that stopped partway through, putting back the files it had
    /// replaced. Returns `false` if there was nothing to undo.
    pub fn recover(&self) -> Result<bool> {
        let journal = self.journal_path();
        if !journal.is_file() {
            return Ok(false);
        }
        if is_locked(&journal) {
            bail!("Another update is being installed right now. Wait for it to finish.");
        }
        let entries = Journal::read(&journal)?;
        restore(&self.dir, &self.backup_dir(), &entries)?;
        fs::remove_file(&journal).context("Couldn't finish undoing the update")?;
        let _ = fs::remove_dir_all(self.backup_dir());
        Ok(true)
    }

    /// Whether this process can create files in the install folder (it can't in protected
    /// folders like Program Files without administrator rights).
    pub fn can_write(&self) -> bool {
        let probe = self
            .dir
            .join(format!(".updater-write-test-{}", std::process::id()));
        match fs::write(&probe, b"") {
            Ok(()) => {
                let _ = fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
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
        self.apply_until(package, version, None)
    }

    /// [`Self::apply`], but with `stop_after` it stops dead after that many swaps, as if
    /// the updater had been killed (for tests).
    fn apply_until(
        &self,
        package: &Package,
        version: &Version,
        stop_after: Option<usize>,
    ) -> Result<()> {
        if self.was_interrupted() {
            bail!("The last update didn't finish and hasn't been undone yet.");
        }
        let backup = self.backup_dir();
        if backup.exists() {
            fs::remove_dir_all(&backup)
                .with_context(|| format!("Couldn't clear {}", backup.display()))?;
        }
        fs::create_dir_all(&self.dir)?;
        let files: Vec<&PathBuf> = package
            .files
            .iter()
            .filter(|rel| !is_user_data(rel))
            .collect();

        // Step 1: copy the new files in next to the install. Nothing installed changes.
        let staged: Result<()> = files.iter().try_for_each(|rel| {
            let to = backup.join(NEW).join(rel);
            create_parent(&to)?;
            fs::copy(package.root.join(rel), &to)
                .with_context(|| format!("Couldn't install {}", rel.display()))?;
            Ok(())
        });
        if let Err(e) = staged {
            let _ = fs::remove_dir_all(&backup);
            return Err(e.context("The update failed, so nothing was changed"));
        }

        // Step 2: swap them in, writing down each swap first.
        let mut journal = Journal::create(&self.journal_path())?;
        let mut swapped = 0;
        let result = files
            .iter()
            .try_for_each(|rel| {
                if stop_after == Some(swapped) {
                    bail!("stopped");
                }
                swapped += 1;
                self.swap(rel, &backup, &mut journal)
            })
            .and_then(|()| {
                if stop_after == Some(swapped) {
                    bail!("stopped");
                }
                self.write_version(version, &backup, &mut journal)
            });
        if stop_after.is_some() && result.is_err() {
            // Simulated kill: leave everything as it is.
            return result;
        }

        match result {
            Ok(()) => {
                journal.commit()?;
                // The running updater's old exe is in here; it goes next time.
                let _ = fs::remove_dir_all(&backup);
                Ok(())
            }
            Err(e) => {
                let entries = journal.close();
                if let Err(restore_err) = restore(&self.dir, &backup, &entries) {
                    // The journal stays, so the next start tries again.
                    return Err(e.context(format!(
                        "The update failed, and undoing it failed too ({restore_err:#})"
                    )));
                }
                let _ = fs::remove_file(self.journal_path());
                let _ = fs::remove_dir_all(&backup);
                Err(e.context("The update failed and the previous version was restored"))
            }
        }
    }

    /// Swaps one staged file into place.
    fn swap(&self, rel: &Path, backup: &Path, journal: &mut Journal) -> Result<()> {
        let target = self.dir.join(rel);
        create_parent(&target)?;
        if target.exists() {
            journal.record(Entry::Replaced(rel.to_path_buf()))?;
            let old = backup.join(OLD).join(rel);
            create_parent(&old)?;
            fs::rename(&target, &old)
                .with_context(|| format!("Couldn't replace {} (is it in use?)", rel.display()))?;
        } else {
            journal.record(Entry::Added(rel.to_path_buf()))?;
        }
        fs::rename(backup.join(NEW).join(rel), &target)
            .with_context(|| format!("Couldn't install {}", rel.display()))
    }

    /// Records `version` in manifest.json, keeping the old manifest so it can be undone.
    fn write_version(&self, version: &Version, backup: &Path, journal: &mut Journal) -> Result<()> {
        let rel = PathBuf::from(manifest::FILE_NAME);
        let current = self.dir.join(&rel);
        if !journal.has(&rel) {
            if current.exists() {
                journal.record(Entry::Replaced(rel.clone()))?;
                let old = backup.join(OLD).join(&rel);
                create_parent(&old)?;
                // Copy then rename, so `old` is never a half-written file.
                let partial = old.with_extension("partial");
                fs::copy(&current, &partial)?;
                fs::rename(&partial, &old)?;
            } else {
                journal.record(Entry::Added(rel))?;
            }
        }
        manifest::write_version(&self.dir, version)
            .context("Couldn't record the new version in manifest.json")
    }

    /// Starts DDLCDesktop, detached from this process.
    pub fn launch_app(&self, args: &[&str]) -> io::Result<()> {
        let mut cmd = Command::new(self.app_exe());
        cmd.args(args)
            .current_dir(&self.dir)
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// An installed file is (about to be) moved to `old/` and replaced.
    Replaced(PathBuf),
    /// A file that wasn't installed before is (about to be) added.
    Added(PathBuf),
}

/// The record of an update in progress. While it is open, other processes can read the
/// file but not open it for writing, which is how they tell the update is still running.
struct Journal {
    file: File,
    entries: Vec<Entry>,
    path: PathBuf,
}

impl Journal {
    fn create(path: &Path) -> Result<Self> {
        create_parent(path)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            options.share_mode(FILE_SHARE_READ);
        }
        let mut file = options
            .open(path)
            .with_context(|| format!("Couldn't create {}", path.display()))?;
        writeln!(file, "{JOURNAL_HEADER}")?;
        file.sync_data()?;
        Ok(Self {
            file,
            entries: Vec::new(),
            path: path.to_path_buf(),
        })
    }

    /// Writes `entry` down (to disk, not just a cache) before the change it describes.
    fn record(&mut self, entry: Entry) -> Result<()> {
        let (kind, rel) = match &entry {
            Entry::Replaced(rel) => ("replaced", rel),
            Entry::Added(rel) => ("added", rel),
        };
        writeln!(self.file, "{kind}\t{}", rel.display())?;
        self.file.sync_data()?;
        self.entries.push(entry);
        Ok(())
    }

    fn has(&self, rel: &Path) -> bool {
        self.entries.iter().any(|e| match e {
            Entry::Replaced(r) | Entry::Added(r) => r == rel,
        })
    }

    /// Makes the update final.
    fn commit(self) -> Result<()> {
        let Journal { file, path, .. } = self;
        drop(file);
        fs::remove_file(&path).context("Couldn't finish the update")
    }

    fn close(self) -> Vec<Entry> {
        self.entries
    }

    fn read(path: &Path) -> Result<Vec<Entry>> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("Couldn't read {}", path.display()))?;
        let mut lines = text.lines();
        if lines.next() != Some(JOURNAL_HEADER) {
            bail!(
                "{} isn't an update journal this updater understands",
                path.display()
            );
        }
        // A last line cut short by a crash is ignored: its change never started.
        Ok(lines
            .filter_map(|line| match line.split_once('\t') {
                Some(("replaced", rel)) => Some(Entry::Replaced(PathBuf::from(rel))),
                Some(("added", rel)) => Some(Entry::Added(PathBuf::from(rel))),
                _ => None,
            })
            .collect())
    }
}

/// Puts back what `entries` changed, newest first. Safe to run more than once.
fn restore(dir: &Path, backup: &Path, entries: &[Entry]) -> Result<()> {
    let mut failed = Vec::new();
    for entry in entries.iter().rev() {
        let result = match entry {
            Entry::Replaced(rel) => {
                let old = backup.join(OLD).join(rel);
                if old.exists() {
                    discard(dir, backup, rel)
                        .and_then(|()| fs::rename(&old, dir.join(rel)).map_err(anyhow::Error::from))
                } else {
                    // Never moved: the installed file is still the old one.
                    Ok(())
                }
            }
            Entry::Added(rel) => discard(dir, backup, rel),
        };
        if let Err(e) = result {
            let rel = match entry {
                Entry::Replaced(r) | Entry::Added(r) => r,
            };
            failed.push(format!("{} ({e})", rel.display()));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        bail!("Couldn't put back {}", failed.join(", "))
    }
}

/// Moves an installed file out of the way (it may be running, so it can't be deleted).
fn discard(dir: &Path, backup: &Path, rel: &Path) -> Result<()> {
    let target = dir.join(rel);
    if !target.exists() {
        return Ok(());
    }
    let to = backup.join(DISCARDED).join(rel);
    create_parent(&to)?;
    if to.exists() {
        fs::remove_file(&to)?;
    }
    fs::rename(&target, &to)?;
    Ok(())
}

fn create_parent(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(parent) => fs::create_dir_all(parent),
        None => Ok(()),
    }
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

    /// Killed partway through: the next start puts everything back.
    #[test]
    fn recovers_an_interrupted_update() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("install");
        fs::create_dir_all(dir.join("lib")).unwrap();
        fs::write(dir.join(APP_EXE), "old").unwrap();
        fs::write(dir.join("lib/a.dll"), "old a").unwrap();
        fs::write(dir.join("manifest.json"), r#"{"version":"2.1.0"}"#).unwrap();

        let pkg = package(
            tmp.path(),
            &[(APP_EXE, "new"), ("new.dll", "n"), ("lib/a.dll", "new a")],
        );
        let install = Install::new(dir.clone());
        for stop_after in 0..=3 {
            assert!(
                install
                    .apply_until(&pkg, &Version::new(2, 2, 0), Some(stop_after))
                    .is_err()
            );
            assert!(install.was_interrupted());
            // Another update must not start on top of it, nor clear its backup.
            install.clean_leftovers();
            assert!(install.apply(&pkg, &Version::new(2, 2, 0)).is_err());

            assert!(install.recover().unwrap());
            assert_eq!(read(dir.join(APP_EXE)), "old", "stopped after {stop_after}");
            assert_eq!(read(dir.join("lib/a.dll")), "old a");
            assert!(!dir.join("new.dll").exists());
            assert_eq!(install.current_version(), Some(Version::new(2, 1, 0)));
            assert!(!install.was_interrupted());
            assert!(!install.recover().unwrap());
        }

        // A swap cut off between its two renames.
        install
            .apply_until(&pkg, &Version::new(2, 2, 0), Some(1))
            .unwrap_err();
        fs::create_dir_all(dir.join(BACKUP_DIR).join(OLD).join("lib")).unwrap();
        fs::rename(
            dir.join("lib/a.dll"),
            dir.join(BACKUP_DIR).join(OLD).join("lib/a.dll"),
        )
        .unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(dir.join(BACKUP_DIR).join(JOURNAL))
            .unwrap()
            .write_all(b"replaced\tlib/a.dll\n")
            .unwrap();
        assert!(install.recover().unwrap());
        assert_eq!(read(dir.join("lib/a.dll")), "old a");

        // And the update works afterwards.
        install.apply(&pkg, &Version::new(2, 2, 0)).unwrap();
        assert_eq!(read(dir.join(APP_EXE)), "new");
    }

    #[test]
    fn user_data_paths() {
        assert!(is_user_data(Path::new("config.json")));
        assert!(is_user_data(Path::new("Data/x.json")));
        assert!(!is_user_data(Path::new("assets/config.json")));
        assert!(!is_user_data(Path::new(APP_EXE)));
    }
}
