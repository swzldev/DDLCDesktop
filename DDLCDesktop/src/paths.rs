//! Locations of every file the application reads or writes.
//!
//! The original build resolved everything relative to the *current working directory*,
//! which broke whenever the app was launched from somewhere else (e.g. "run on boot",
//! where Windows starts the process in `System32`). Paths are now resolved against a
//! single root directory, discovered once at startup.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

/// Environment variable that overrides the root directory (handy for development).
pub const ROOT_ENV_VAR: &str = "DDLC_DESKTOP_ROOT";

#[derive(Debug, Clone)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Finds the installation root, in order of preference:
    /// 1. the `DDLC_DESKTOP_ROOT` environment variable,
    /// 2. the directory containing the executable, if it has an `assets` folder,
    /// 3. the current working directory.
    pub fn discover() -> Self {
        if let Some(root) = std::env::var_os(ROOT_ENV_VAR) {
            return Self::new(root);
        }

        if let Some(exe_dir) = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            && exe_dir.join("assets").is_dir()
        {
            return Self::new(exe_dir);
        }

        Self::new(std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn assets(&self) -> PathBuf {
        self.root.join("assets")
    }

    pub fn images(&self) -> PathBuf {
        self.assets().join("images")
    }

    pub fn gui(&self) -> PathBuf {
        self.assets().join("gui")
    }

    /// Fonts extracted from the game's `fonts.rpa` by the installer.
    pub fn fonts(&self) -> PathBuf {
        self.gui().join("font")
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn manifest_file(&self) -> PathBuf {
        self.root.join("manifest.json")
    }

    pub fn log_file(&self) -> PathBuf {
        self.root.join("log.txt")
    }

    pub fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    pub fn history_file(&self) -> PathBuf {
        self.data_dir().join("chat_sessions.json")
    }

    pub fn updater_exe(&self) -> PathBuf {
        if cfg!(windows) {
            self.root.join("Updater.exe")
        } else {
            self.root.join("Updater")
        }
    }

    /// Checks that the game assets have been installed, with friendly error messages.
    pub fn verify_assets(&self) -> Result<()> {
        if !self.assets().is_dir() {
            bail!("Assets directory './assets/' not found (you may have a corrupted installation)");
        }
        if !self.images().is_dir() {
            bail!(
                "Assets images directory './assets/images/' not found \
                 (did you read the installation instructions on the github?)"
            );
        }
        if !self.gui().is_dir() {
            bail!(
                "Assets GUI directory './assets/gui/' not found \
                 (did you read the installation instructions on the github?)"
            );
        }
        Ok(())
    }
}
