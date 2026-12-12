//! DDLCDesktop updater: checks GitHub for new releases and installs them.
//!
//! * [`cli`]      – command-line arguments
//! * [`commands`] – what each command does
//! * [`github`]   – release lookup through the GitHub API
//! * [`download`] – streamed, verified downloads
//! * [`elevate`]  – re-running as administrator for protected folders
//! * [`package`]  – unpacking release zips
//! * [`install`]  – the install folder: apply with rollback, relaunch the app
//! * [`manifest`] – the installed version (`manifest.json`)
//! * [`version`]  – version parsing and ordering
//! * [`console`]  – progress bars and prompts

mod cli;
mod commands;
mod console;
mod download;
mod elevate;
mod github;
mod install;
mod manifest;
mod package;
mod version;

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;

use crate::cli::{Cli, Command};
use crate::install::Install;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let install = cli.dir.clone().map_or_else(Install::locate, Install::new);
    let restart = cli.restart;
    let recovering = matches!(cli.command, Some(Command::Recover));
    // A previous update leaves its old updater behind (it was running at the time). An
    // update that stopped partway is left for `recover` (or undone before installing).
    install.clean_leftovers();

    let code = match commands::run(cli, &install) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e:#}");
            console::pause_if_own_window();
            if e.chain().any(|c| c.is::<github::RateLimited>()) {
                ExitCode::from(github::RateLimited::EXIT_CODE)
            } else {
                ExitCode::from(2)
            }
        }
    };

    if restart {
        // Tells the app what happened, so it can tell the user. These flags are read by
        // DDLCDesktop (services/updater.rs).
        let args: &[&str] = match recovering {
            false => &[],
            true if install.was_interrupted() => &["--update-recovery-failed"],
            true => &["--update-restored"],
        };
        relaunch(&install, args);
    }
    code
}

/// Starts DDLCDesktop again (the app quits when it hands over to the updater).
fn relaunch(install: &Install, args: &[&str]) {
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
    if let Err(e) = install.launch_app(args) {
        eprintln!("Couldn't start DDLCDesktop: {e}");
    }
}
