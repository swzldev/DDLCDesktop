//! Integrations with the outside world. Each is independent of the UI and of each other.

pub mod autostart;
pub mod music;
pub mod presence;
pub mod sound;
pub mod updater;

/// The DDLC Desktop Discord server. Change the invite here only: the app, its scripted
/// stories and the settings button all use this. The installer has its own copy
/// (Installer/FinishedPage.cs) and the README links it too.
pub const DISCORD_INVITE: &str = "https://discord.gg/ffYpaKHXyq";

/// Opens a URL in the user's browser.
pub fn open_url(url: &str) -> std::io::Result<()> {
    open::that_detached(url)
}

pub fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub fn set_clipboard_text(text: &str) {
    if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_owned())) {
        log::warn!("Failed to set clipboard text: {e}");
    }
}

/// OpenRouter's list of models, linked from the model setting.
pub const OPENROUTER_MODELS: &str = "https://openrouter.ai/models";
