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
//! * [`config`], [`history`]  – persistence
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
mod paths;
mod platform;
mod render;
mod services;
mod story;
mod text_edit;
mod tray;
mod ui;
mod util;

fn main() {
    let paths = paths::AppPaths::discover();
    logging::init(&paths.log_file());
    log::info!("Root directory: {}", paths.root().display());

    std::panic::set_hook(Box::new(|info| {
        log::error!(
            "FATAL ERROR: {info}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        log::logger().flush();
        platform::fatal_dialog("The application has crashed. Check log.txt for details.");
    }));

    if let Err(e) = app::run(paths) {
        log::error!("FATAL ERROR: {e:#}");
        log::logger().flush();
        platform::fatal_dialog(&format!("{e:#}"));
        std::process::exit(1);
    }
}
