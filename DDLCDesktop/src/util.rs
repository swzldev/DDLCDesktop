//! Small shared helpers.

use std::io;
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

/// A thread-safe callback used by background services to wake the UI event loop when
/// they have a result ready. Keeps services completely decoupled from the windowing layer.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// A waker that does nothing (useful for tests).
#[allow(dead_code)]
pub fn noop_waker() -> Waker {
    Arc::new(|| {})
}

/// Serialises `value` as pretty JSON (4-space indent, matching the original files) and
/// writes it atomically: write to a temp file, then rename over the target. A crash
/// mid-write can therefore never leave a truncated config/history file behind.
pub fn write_json_atomic<T: Serialize + ?Sized>(path: &Path, value: &T) -> io::Result<()> {
    let mut bytes = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut bytes, formatter);
    value.serialize(&mut ser).map_err(io::Error::other)?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, path)
}

/// A random number below `n` (which must not be 0).
pub fn random_below(n: u64) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(()) % n
}

/// Current time as used in chat history timestamps (UTC, `YYYY-MM-DD HH:MM:SS`).
pub fn timestamp_now() -> String {
    chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}
