//! DDLCDesktop updater: checks GitHub for new releases and installs them.
//!
//! * [`cli`]      – command-line arguments
//! * [`commands`] – what each command does
//! * [`github`]   – release lookup through the GitHub API
//! * [`download`] – streamed, verified downloads
//! * [`package`]  – unpacking release zips
//! * [`install`]  – the install folder: apply with rollback, relaunch the app
//! * [`manifest`] – the installed version (`manifest.json`)
//! * [`version`]  – version parsing and ordering
//! * [`console`]  – progress bars and prompts

mod cli;
mod commands;
mod console;
mod download;
mod github;
mod install;
mod manifest;
mod package;
mod version;

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;

use crate::cli::Cli;
use crate::install::Install;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let install = cli.dir.clone().map_or_else(Install::locate, Install::new);
    let restart = cli.restart;
    // A previous update leaves its old updater behind (it was running at the time).
    install.clean_leftovers();

    let code = match commands::run(cli, &install) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e:#}");
            console::pause_if_own_window();
            ExitCode::from(2)
        }
    };

    if restart {
        relaunch(&install);
    }
    code
}

/// Starts DDLCDesktop again (the app quits when it hands over to the updater).
fn relaunch(install: &Install) {
    if !install.app_exe().is_file() {
        return;
    }
    // The app may still be shutting down if there was nothing to install.
    if install
        .wait_for_app_exit(Duration::from_secs(15), || {})
        .is_err()
    {
        return;
    }
    if let Err(e) = install.launch_app() {
        eprintln!("Couldn't start DDLCDesktop: {e}");
    }
}
