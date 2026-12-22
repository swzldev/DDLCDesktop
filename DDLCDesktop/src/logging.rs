//! A tiny file logger behind the standard `log` facade.
//!
//! Every module just uses `log::info!` etc.; this is the only place that knows where the
//! output goes. The log file is rotated to `log.txt.old` once it exceeds 5 MB.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use log::{LevelFilter, Log, Metadata, Record};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

struct FileLogger {
    file: Mutex<Option<File>>,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // Keep noisy dependencies quiet; our own crate logs at every level.
        metadata.target().starts_with(env!("CARGO_CRATE_NAME"))
            || metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "[{} {:<5} {}] {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            record.level(),
            record.target(),
            redact(&record.args().to_string())
        );

        if cfg!(debug_assertions) {
            eprint!("{line}");
        }
        if let Ok(mut guard) = self.file.lock()
            && let Some(file) = guard.as_mut()
        {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock()
            && let Some(file) = guard.as_mut()
        {
            let _ = file.flush();
        }
    }
}

/// Hides account ids and API keys. People attach their log to bug reports, and services put
/// the user's account id in their error messages.
fn redact(text: &str) -> String {
    const MARKERS: [&str; 4] = ["user_", "sk-", "AIza", "gsk_"];
    const MIN_CHARS: usize = 16;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(word) = rest.find(|c: char| c.is_ascii_alphanumeric()) {
        out.push_str(&rest[..word]);
        rest = &rest[word..];
        let part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let (token, after) = rest.split_at(end);
        match MARKERS.iter().find(|m| token.starts_with(**m)) {
            Some(marker) if token.len() >= marker.len() + MIN_CHARS => {
                out.push_str(marker);
                out.push_str("[hidden]");
            }
            _ => out.push_str(token),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Opens (and if necessary rotates) the log file and installs the global logger.
///
/// Logging is best-effort: if the file cannot be opened the app still runs.
pub fn init(path: &Path) {
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let mut old = path.as_os_str().to_owned();
        old.push(".old");
        let _ = fs::rename(path, old);
    }

    let file = OpenOptions::new().create(true).append(true).open(path).ok();
    let logger = FileLogger {
        file: Mutex::new(file),
    };

    if log::set_logger(Box::leak(Box::new(logger))).is_ok() {
        log::set_max_level(LevelFilter::Debug);
    }

    log::info!("=== DDLC Desktop {} started ===", crate::VERSION);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_account_ids_stay_out_of_the_log() {
        let key = "0123456789abcdefABCDEF";
        assert_eq!(
            redact(&format!(r#"{{"user_id":"user_{key}"}} sk-or-v1-{key}, AIza{key} gsk_{key}é"#)),
            r#"{"user_id":"user_[hidden]"} sk-[hidden], AIza[hidden] gsk_[hidden]é"#
        );
        let plain = "Reply from ~z-ai/glm-latest:free after 1.3s (user_name, task-list) \n…";
        assert_eq!(redact(plain), plain);
    }
}
