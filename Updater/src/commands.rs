//! What each command does, built from the pieces in the other modules.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::cli::{Cli, Command};
use crate::console::{self, Progress};
use crate::download;
use crate::github::{GitHub, Release};
use crate::install::Install;
use crate::package::{self, Package};
use crate::version::Version;

/// Releases before this use a different layout and can't be installed by the updater.
const MIN_SUPPORTED: Version = Version::new(2, 0, 0);

/// How long to wait for DDLCDesktop to close before giving up.
const APP_EXIT_TIMEOUT: Duration = Duration::from_secs(60);

pub fn run(cli: Cli, install: &Install) -> Result<ExitCode> {
    let updater = Updater {
        install,
        github: GitHub::new(&cli.repo)?,
        prerelease: cli.prerelease,
    };
    match cli.command.unwrap_or(Command::Status) {
        Command::Status => updater.status(),
        Command::Check { json } => updater.check(json),
        Command::Upgrade => updater.upgrade(),
        Command::Install { version, yes, file } => updater.install(version, yes, file),
        Command::List => updater.list(),
    }
}

struct Updater<'a> {
    install: &'a Install,
    github: GitHub,
    prerelease: bool,
}

impl Updater<'_> {
    fn status(&self) -> Result<ExitCode> {
        let current = self.install.current_version();
        match &current {
            Some(v) => println!("DDLCDesktop {v}"),
            None => println!("DDLCDesktop (version unknown)"),
        }
        println!("Installed in {}", self.install.dir().display());

        match self.github.latest(self.prerelease) {
            Ok(latest) if is_newer(&latest.version, current.as_ref()) => println!(
                "\nUpdate available: {} -> {}. Run `Updater upgrade` to install it.",
                display(current.as_ref()),
                latest.version
            ),
            Ok(latest) => println!("\nUp to date (the latest release is {}).", latest.version),
            Err(e) => println!("\nCouldn't check for updates: {e:#}"),
        }
        Ok(ExitCode::SUCCESS)
    }

    fn check(&self, json: bool) -> Result<ExitCode> {
        let current = self.install.current_version();
        let latest = self.github.latest(self.prerelease)?;
        let available = is_newer(&latest.version, current.as_ref());

        if json {
            let report = serde_json::json!({
                "installed": current.as_ref().map(ToString::to_string),
                "latest": latest.version.to_string(),
                "update_available": available,
                "release_page": latest.page,
            });
            println!("{report}");
        } else if available {
            println!(
                "Update available: {} -> {}",
                display(current.as_ref()),
                latest.version
            );
        } else {
            println!("Up to date ({})", display(current.as_ref()));
        }
        Ok(if available {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        })
    }

    fn upgrade(&self) -> Result<ExitCode> {
        let current = self.install.current_version();
        let latest = self.github.latest(self.prerelease)?;
        if !is_newer(&latest.version, current.as_ref()) {
            println!("DDLCDesktop is up to date ({}).", display(current.as_ref()));
            return Ok(ExitCode::SUCCESS);
        }
        println!(
            "Updating DDLCDesktop {} -> {}",
            display(current.as_ref()),
            latest.version
        );
        self.install_release(&latest)?;
        Ok(ExitCode::SUCCESS)
    }

    fn install(
        &self,
        version: Option<String>,
        yes: bool,
        file: Option<PathBuf>,
    ) -> Result<ExitCode> {
        let requested = version.as_deref().map(Version::parse).transpose()?;

        if let Some(file) = file {
            let staging = Staging::new("local")?;
            let package = package::extract(&file, &staging.path().join("files"))?;
            let Some(version) = requested.or_else(|| package.version()) else {
                bail!(
                    "Couldn't tell which version {} contains. Give it too, e.g. `Updater install 2.1.0 --file <zip>`.",
                    file.display()
                );
            };
            if !self.confirm(&version, yes)? {
                return Ok(ExitCode::SUCCESS);
            }
            self.finish(&package, &version)?;
            return Ok(ExitCode::SUCCESS);
        }

        let release = match &requested {
            Some(v) => self.github.release(v)?,
            None => self.github.latest(self.prerelease)?,
        };
        if !self.confirm(&release.version, yes)? {
            return Ok(ExitCode::SUCCESS);
        }
        self.install_release(&release)?;
        Ok(ExitCode::SUCCESS)
    }

    fn list(&self) -> Result<ExitCode> {
        let current = self.install.current_version();
        let releases = self.github.releases()?;
        if releases.is_empty() {
            println!("No releases found.");
        }
        for release in releases {
            let mut notes = Vec::new();
            if release.prerelease {
                notes.push("pre-release");
            }
            if current.as_ref() == Some(&release.version) {
                notes.push("installed");
            }
            if release.version < MIN_SUPPORTED || release.package().is_none() {
                notes.push("can't be installed by the updater");
            }
            let notes = if notes.is_empty() {
                String::new()
            } else {
                format!("  ({})", notes.join(", "))
            };
            println!(
                "{}",
                format!("{:<14}{notes}", release.version.to_string()).trim_end()
            );
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Checks `version` can be installed, asking first if it would reinstall or
    /// downgrade. `false` means the user said no.
    fn confirm(&self, version: &Version, yes: bool) -> Result<bool> {
        if version < &MIN_SUPPORTED {
            bail!("Versions before {MIN_SUPPORTED} can't be installed by the updater.");
        }
        let Some(current) = self.install.current_version() else {
            return Ok(true);
        };
        if yes || version > &current {
            return Ok(true);
        }
        let what = if version == &current {
            "already installed".to_string()
        } else {
            format!("older than the installed version ({current})")
        };
        match console::confirm(&format!(
            "DDLCDesktop {version} is {what}. Install it anyway?"
        )) {
            Some(true) => Ok(true),
            Some(false) => {
                println!("Cancelled.");
                Ok(false)
            }
            None => bail!("DDLCDesktop {version} is {what}. Use --yes to install it anyway."),
        }
    }

    fn install_release(&self, release: &Release) -> Result<()> {
        let version = &release.version;
        let Some(asset) = release.package() else {
            bail!(
                "Release {} has no DDLCDesktop package to install (see {}).",
                version.tag(),
                release.page
            );
        };

        let staging = Staging::new(&version.to_string())?;
        let zip = staging.path().join(&asset.name);
        let mut progress = Progress::new("Downloading");
        let downloaded =
            download::download(self.github.client(), asset, &zip, &mut |done, total| {
                progress.update(done, total)
            });
        progress.finish();
        downloaded?;
        if asset.sha256.is_some() {
            println!("Download verified.");
        }

        let package = package::extract(&zip, &staging.path().join("files"))?;
        self.finish(&package, version)
    }

    /// Swaps the unpacked package into the install folder.
    fn finish(&self, package: &Package, version: &Version) -> Result<()> {
        self.install.wait_for_app_exit(APP_EXIT_TIMEOUT, || {
            println!("Waiting for DDLCDesktop to close...")
        })?;
        println!("Installing...");
        self.install.apply(package, version)?;
        println!("DDLCDesktop {version} installed.");
        Ok(())
    }
}

/// Whether `latest` should replace `current`. An unknown install always updates.
fn is_newer(latest: &Version, current: Option<&Version>) -> bool {
    current.is_none_or(|current| latest > current)
}

fn display(version: Option<&Version>) -> String {
    version.map_or_else(|| "unknown".to_string(), ToString::to_string)
}

/// A scratch folder for one update, removed when dropped.
struct Staging(PathBuf);

impl Staging {
    fn new(name: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!("DDLCDesktop-update-{name}"));
        if path.exists() {
            fs::remove_dir_all(&path)
                .with_context(|| format!("Couldn't clear {}", path.display()))?;
        }
        fs::create_dir_all(&path).with_context(|| format!("Couldn't create {}", path.display()))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_installs_update() {
        let v = Version::new(2, 1, 0);
        assert!(is_newer(&v, None));
        assert!(is_newer(&v, Some(&Version::new(2, 0, 0))));
        assert!(!is_newer(&v, Some(&v)));
        assert!(!is_newer(&v, Some(&Version::new(3, 0, 0))));
    }
}
