//! Command-line interface. `check` and `upgrade` keep the meaning the app has always
//! relied on: `check` exits with 1 when an update is available.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::github::DEFAULT_REPO;

#[derive(Debug, Parser)]
#[command(
    name = "Updater",
    version,
    about = "Installs and updates DDLCDesktop from its GitHub releases.",
    after_help = "With no command, shows the installed and latest versions."
)]
pub struct Cli {
    /// DDLCDesktop's install folder [default: this updater's folder]
    #[arg(long, global = true, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// GitHub repository to install from (owner/name)
    #[arg(long, global = true, value_name = "REPO", default_value = DEFAULT_REPO)]
    pub repo: String,

    /// Use the release zips in this folder instead of GitHub, for testing updates without
    /// publishing a release. Name them DDLCDesktop-v<version>.zip
    #[arg(long, global = true, value_name = "DIR", env = "DDLC_UPDATER_RELEASES")]
    pub releases_dir: Option<PathBuf>,

    /// Consider pre-releases (betas) too
    #[arg(long, global = true)]
    pub prerelease: bool,

    /// Start DDLCDesktop when finished, whether or not anything was installed
    #[arg(long, global = true)]
    pub restart: bool,

    /// Set on the copy of the updater started with administrator rights, so it never
    /// tries to elevate again
    #[arg(long, global = true, hide = true)]
    pub elevated: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the installed and latest versions
    Status,

    /// Check for an update. Exit code: 0 = up to date, 1 = update available, 2 = error
    Check {
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },

    /// Install the latest version if it's newer than the installed one
    Upgrade,

    /// Install a specific version (or the latest), even if it's older
    Install {
        /// Version to install, e.g. 2.1.0 [default: latest]
        version: Option<String>,

        /// Don't ask before reinstalling or downgrading
        #[arg(long, short = 'y')]
        yes: bool,

        /// Install from a downloaded package instead of GitHub
        #[arg(long, value_name = "ZIP")]
        file: Option<PathBuf>,
    },

    /// List the releases that can be installed
    List,

    /// Undo an update that stopped partway through (DDLCDesktop runs this when it finds
    /// one)
    Recover,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn app_invocations_parse() {
        let cli = Cli::try_parse_from(["Updater", "upgrade", "--restart"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Upgrade)) && cli.restart);
        let cli = Cli::try_parse_from(["Updater", "check"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Check { json: false })));
        let cli = Cli::try_parse_from(["Updater", "recover", "--restart"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Recover)) && cli.restart);
        let cli = Cli::try_parse_from(["Updater", "install", "2.1.0", "-y"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Install { yes: true, .. })
        ));
    }
}
