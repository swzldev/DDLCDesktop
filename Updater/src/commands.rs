//! What each command does, built from the pieces in the other modules.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::cli::{Cli, Command};
use crate::console::{self, Progress};
use crate::download;
use crate::elevate;
use crate::github::{GitHub, Release};
use crate::install::Install;
use crate::package::{self, Package};
use crate::version::Version;

/// Releases before this use a different layout and can't be installed by the updater.
const MIN_SUPPORTED: Version = Version::new(2, 0, 0);

/// How long to wait for DDLCDesktop to close before giving up.
const APP_EXIT_TIMEOUT: Duration = Duration::from_secs(60);

pub fn run(cli: Cli, install: &Install) -> Result<ExitCode> {
    if let Some(dir) = &cli.releases_dir {
        // stderr, so `check --json` output stays valid
        eprintln!(
            "Using the test releases in {} instead of GitHub.",
            dir.display()
        );
    }
    let updater = Updater {
        install,
        github: GitHub::new(&cli.repo, cli.releases_dir.as_deref())?,
        repo: cli.repo.clone(),
        releases_dir: cli.releases_dir.clone(),
        prerelease: cli.prerelease,
        elevated: cli.elevated,
    };
    match cli.command.unwrap_or(Command::Status) {
        Command::Status => updater.status(),
        Command::Check { json } => updater.check(json),
        Command::Upgrade => updater.upgrade(),
        Command::Install { version, yes, file } => updater.install(version, yes, file),
        Command::List => updater.list(),
        Command::Recover => updater.recover(),
    }
}

struct Updater<'a> {
    install: &'a Install,
    github: GitHub,
    repo: String,
    releases_dir: Option<PathBuf>,
    prerelease: bool,
    /// This is the copy started with administrator rights.
    elevated: bool,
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
        if let Some(code) = self.install_elevated_if_needed(&latest.version, None)? {
            return Ok(code);
        }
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
            if let Some(code) = self.install_elevated_if_needed(&version, Some(&file))? {
                return Ok(code);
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
        if let Some(code) = self.install_elevated_if_needed(&release.version, None)? {
            return Ok(code);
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

    fn recover(&self) -> Result<ExitCode> {
        if !self.install.was_interrupted() {
            println!("Nothing to undo: the last update finished.");
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(code) = self.elevate_if_needed(vec!["recover".into()])? {
            return Ok(code);
        }
        self.install.recover()?;
        println!(
            "The last update didn't finish, so the previous version of DDLCDesktop was restored."
        );
        Ok(ExitCode::SUCCESS)
    }

    /// Installs `version` as administrator if the install folder needs it.
    fn install_elevated_if_needed(
        &self,
        version: &Version,
        file: Option<&Path>,
    ) -> Result<Option<ExitCode>> {
        // The elevated copy gets an exact version and `--yes` (the user has already been
        // asked).
        let mut args: Vec<OsString> =
            vec!["install".into(), version.to_string().into(), "--yes".into()];
        if let Some(file) = file {
            args.push("--file".into());
            args.push(std::path::absolute(file)?.into());
        }
        self.elevate_if_needed(args)
    }

    /// When the install folder needs administrator rights, runs the updater command
    /// `args` in a copy started as administrator and returns its result. `None` means no
    /// elevation is needed and the command can go ahead here.
    ///
    /// The elevated copy never gets `--restart`: DDLCDesktop is started again from this
    /// process so it doesn't run as administrator.
    fn elevate_if_needed(&self, mut args: Vec<OsString>) -> Result<Option<ExitCode>> {
        if self.install.can_write() {
            return Ok(None);
        }
        let dir = std::path::absolute(self.install.dir())?;
        if self.elevated {
            bail!("Can't write to {} even as administrator.", dir.display());
        }
        println!(
            "Changing DDLCDesktop in {} needs administrator permission. Asking for it...",
            dir.display()
        );

        // An elevated process doesn't get this one's environment, so pass the releases
        // folder on even if it came from DDLC_UPDATER_RELEASES.
        if let Some(dir) = &self.releases_dir {
            args.push("--releases-dir".into());
            args.push(std::path::absolute(dir)?.into());
        }
        if self.prerelease {
            args.push("--prerelease".into());
        }
        args.extend([
            "--repo".into(),
            self.repo.clone().into(),
            "--dir".into(),
            dir.into(),
            "--elevated".into(),
        ]);

        match elevate::run_elevated(&args)? {
            0 => Ok(Some(ExitCode::SUCCESS)),
            code => {
                eprintln!(
                    "That didn't work (exit code {code}). See the administrator window for details."
                );
                Ok(Some(ExitCode::from(2)))
            }
        }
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
        if self.install.recover()? {
            println!("The last update didn't finish, so it was undone first.");
        }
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
