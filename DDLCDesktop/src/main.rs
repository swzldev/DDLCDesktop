//! DDLC Desktop: an AI-driven DDLC character that lives on your desktop.
//!
//! Module map:
//! * [`app`]        – window + event loop shell
//! * [`controller`] – character behaviour (conversation, menus, setup)
//! * [`ui`]         – turns controller state into a drawable frame + hit regions
//! * [`render`]     – CPU rasteriser (sprites, text)
//! * [`platform`]   – getting pixels onto a transparent window per OS
//! * [`ai`]         – prompt building, response parsing, async requests
//! * [`character`], [`story`] – static content
//! * [`config`], [`history`]  – persistence ([`migrate`] moves data from old installs,
//!   [`secrets`] keeps the API key in the OS credential store)
//! * [`services`]   – Discord presence, updater, autostart, clipboard
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod app;
mod character;
mod config;
mod controller;
mod history;
mod keys;
mod logging;
mod migrate;
mod paths;
mod platform;
mod render;
mod secrets;
mod services;
mod story;
mod text_edit;
mod tray;
mod ui;
mod util;

/// This build's version: the crate version, unless `DDLC_BUILD_VERSION` was set when
/// building (test release packages use it to look newer than the installed build).
pub const VERSION: &str = match option_env!("DDLC_BUILD_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() {
    let paths = paths::AppPaths::discover();
    // Before logging starts, so an old log.txt moves over too.
    let migration = migrate::migrate_legacy_data(&paths);
    logging::init(&paths.log_file());
    log::info!("Root directory: {}", paths.root().display());
    log::info!("User data directory: {}", paths.user_dir().display());
    for note in &migration {
        note.log();
    }

    let log_file = paths.log_file();
    std::panic::set_hook(Box::new(move |info| {
        log::error!(
            "FATAL ERROR: {info}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        log::logger().flush();
        platform::fatal_dialog(&format!(
            "The application has crashed. Check {} for details.",
            log_file.display()
        ));
    }));

    // An update that stopped partway is undone by the updater before anything else
    // (even writing manifest.json would get in its way).
    let mut notice = services::updater::recovery_notice(std::env::args());
    if notice.is_none() && services::updater::update_interrupted(paths.root()) {
        log::warn!("The last update didn't finish; starting the updater to undo it");
        let updater = services::updater::Updater::new(paths.updater_exe(), paths.root().into());
        match updater.launch_recovery() {
            Ok(()) => return,
            Err(e) => {
                log::error!("Couldn't start the updater to undo the last update: {e}");
                notice = Some(services::updater::RECOVERY_FAILED_MESSAGE);
            }
        }
    }

    let Some(wait_for_show) = platform::claim_single_instance() else {
        log::info!("Another copy is already running; showing that one");
        return;
    };
    if let Err(e) = app::run(paths, notice, wait_for_show) {
        log::error!("FATAL ERROR: {e:#}");
        log::logger().flush();
        platform::fatal_dialog(&format!("{e:#}"));
        std::process::exit(1);
    }
}
