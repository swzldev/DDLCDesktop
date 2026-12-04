//! Integrations with the outside world. Each is independent of the UI and of each other.

pub mod autostart;
pub mod presence;
pub mod updater;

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
