//! Moves user data from the install folder, where versions up to 2.1 kept it, to the
//! per-user data folder.
//!
//! Runs at every start but only does work while old files are still next to the exe.
//! Each item is handled on its own:
//!
//! * Not in the user folder yet: it is moved there.
//! * Already in the user folder (e.g. from another install that migrated first): the
//!   user folder's copy wins, and the old one is deleted.
//!
//! If an old file can't be deleted (for example in a folder that needs administrator
//! rights), it is left behind. Next start it is found again, but because the user folder
//! now has that item, it is only deleted, never copied over newer data. So the move
//! itself happens once.

use std::fs;
use std::io;
use std::path::Path;

use crate::paths::AppPaths;

/// What the old versions stored next to the executable.
const LEGACY_ITEMS: &[&str] = &["config.json", "data", "log.txt", "log.txt.old"];

/// Something worth logging. Migration runs before the logger exists, so it reports back
/// instead of logging directly.
#[derive(Debug, PartialEq, Eq)]
pub enum Note {
    Info(String),
    Warn(String),
}

impl Note {
    pub fn log(&self) {
        match self {
            Note::Info(msg) => log::info!("{msg}"),
            Note::Warn(msg) => log::warn!("{msg}"),
        }
    }
}

/// Moves any old user data from the install folder into the user folder.
pub fn migrate_legacy_data(paths: &AppPaths) -> Vec<Note> {
    migrate(paths.root(), paths.user_dir())
}

fn migrate(old_dir: &Path, new_dir: &Path) -> Vec<Note> {
    let mut notes = Vec::new();
    if same_dir(old_dir, new_dir) {
        return notes;
    }
    let pending: Vec<&str> = LEGACY_ITEMS
        .iter()
        .copied()
        .filter(|name| old_dir.join(name).symlink_metadata().is_ok())
        .collect();
    if pending.is_empty() {
        return notes;
    }
    if let Err(e) = fs::create_dir_all(new_dir) {
        notes.push(Note::Warn(format!(
            "Couldn't create {} to move user data into: {e}",
            new_dir.display()
        )));
        return notes;
    }

    for name in pending {
        let old = old_dir.join(name);
        let new = new_dir.join(name);

        if new.symlink_metadata().is_ok() {
            notes.push(Note::Info(format!(
                "{name} is already in {}; deleting the old copy in {}",
                new_dir.display(),
                old_dir.display()
            )));
        } else {
            match move_item(&old, &new) {
                Ok(()) => {
                    notes.push(Note::Info(format!(
                        "Moved {name} from {} to {}",
                        old_dir.display(),
                        new_dir.display()
                    )));
                    continue;
                }
                // Copying failed: leave everything where it was and try again next start.
                Err(MoveError::Copy(e)) => {
                    notes.push(Note::Warn(format!(
                        "Couldn't move {name} to {}: {e}",
                        new_dir.display()
                    )));
                    continue;
                }
                // Copied, but the original couldn't be deleted: fall through to the warning.
                Err(MoveError::Delete) => {
                    notes.push(Note::Info(format!(
                        "Copied {name} from {} to {}",
                        old_dir.display(),
                        new_dir.display()
                    )));
                }
            }
        }

        if let Err(e) = remove(&old) {
            notes.push(Note::Warn(format!(
                "Couldn't delete the old {} (it will be ignored): {e}",
                old.display()
            )));
        }
    }
    notes
}

enum MoveError {
    /// Nothing was moved.
    Copy(io::Error),
    /// The item is in its new place, but the original is still there too.
    Delete,
}

/// Moves a file or folder, falling back to copy-and-delete when renaming isn't possible
/// (another drive, or no permission to delete from the old folder).
fn move_item(from: &Path, to: &Path) -> Result<(), MoveError> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if let Err(e) = copy(from, to) {
        let _ = remove(to);
        return Err(MoveError::Copy(e));
    }
    remove(from).map_err(|_| MoveError::Delete)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

fn remove(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("install");
        let new = tmp.path().join("appdata").join("DDLCDesktop");
        fs::create_dir_all(old.join("data")).unwrap();
        (tmp, old, new)
    }

    fn read(path: std::path::PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn moves_old_data_once() {
        let (_tmp, old, new) = setup();
        fs::write(old.join("config.json"), "old config").unwrap();
        fs::write(old.join("data/chat_sessions.json"), "old chats").unwrap();
        fs::write(old.join("log.txt"), "old log").unwrap();
        fs::write(old.join("manifest.json"), "stays").unwrap();

        let notes = migrate(&old, &new);
        assert!(
            notes.iter().all(|n| matches!(n, Note::Info(_))),
            "{notes:?}"
        );
        assert_eq!(read(new.join("config.json")), "old config");
        assert_eq!(read(new.join("data/chat_sessions.json")), "old chats");
        assert_eq!(read(new.join("log.txt")), "old log");
        assert!(!old.join("config.json").exists());
        assert!(!old.join("data").exists());
        assert!(old.join("manifest.json").exists());

        // Nothing left to do on the next start.
        assert!(migrate(&old, &new).is_empty());
    }

    #[test]
    fn keeps_existing_user_data() {
        let (_tmp, old, new) = setup();
        fs::create_dir_all(new.join("data")).unwrap();
        fs::write(new.join("config.json"), "current").unwrap();
        fs::write(new.join("data/chat_sessions.json"), "current chats").unwrap();
        fs::write(old.join("config.json"), "other install").unwrap();
        fs::write(old.join("data/chat_sessions.json"), "other chats").unwrap();
        fs::write(old.join("log.txt"), "old log").unwrap();

        migrate(&old, &new);
        assert_eq!(read(new.join("config.json")), "current");
        assert_eq!(read(new.join("data/chat_sessions.json")), "current chats");
        // Items missing from the user folder still move over.
        assert_eq!(read(new.join("log.txt")), "old log");
        assert!(!old.join("config.json").exists());
        assert!(!old.join("data").exists());
        assert!(!old.join("log.txt").exists());
    }

    #[test]
    fn same_folder_is_left_alone() {
        let (_tmp, old, _new) = setup();
        fs::write(old.join("config.json"), "x").unwrap();
        assert!(migrate(&old, &old).is_empty());
        assert!(old.join("config.json").exists());
    }

    /// A file that can't be deleted is copied once, then only ever deleted (never copied
    /// over newer data).
    #[cfg(windows)]
    #[test]
    fn undeletable_old_file() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;

        let (_tmp, old, new) = setup();
        fs::write(old.join("config.json"), "old config").unwrap();
        // Holding it open without delete sharing makes renames and deletes fail.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(old.join("config.json"))
            .unwrap();

        let notes = migrate(&old, &new);
        assert_eq!(read(new.join("config.json")), "old config");
        assert!(old.join("config.json").exists());
        assert!(
            notes.iter().any(|n| matches!(n, Note::Warn(_))),
            "{notes:?}"
        );

        // The app saves newer settings; the next start must not overwrite them.
        fs::write(new.join("config.json"), "newer").unwrap();
        migrate(&old, &new);
        assert_eq!(read(new.join("config.json")), "newer");

        drop(lock);
        migrate(&old, &new);
        assert!(!old.join("config.json").exists());
        assert_eq!(read(new.join("config.json")), "newer");
    }
}
