//! `manifest.json` in the install directory records the installed version. DDLCDesktop
//! writes it on every start; the updater writes it after installing.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::version::Version;

pub const FILE_NAME: &str = "manifest.json";

/// The installed version, or `None` if the manifest is missing or unreadable.
pub fn read_version(dir: &Path) -> Option<Version> {
    let text = fs::read_to_string(dir.join(FILE_NAME)).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    Version::parse(json.get("version")?.as_str()?).ok()
}

/// Records `version` as installed, keeping any other fields the manifest has.
pub fn write_version(dir: &Path, version: &Version) -> io::Result<()> {
    let path = dir.join(FILE_NAME);
    let mut fields = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Map<String, Value>>(&text).ok())
        .unwrap_or_default();
    fields.insert("version".into(), Value::String(version.to_string()));

    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&fields)?)?;
    fs::rename(&tmp, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_other_fields() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_version(dir.path()), None);

        fs::write(dir.path().join(FILE_NAME), r#"{"version":"2.0.0","x":1}"#).unwrap();
        assert_eq!(read_version(dir.path()), Some(Version::new(2, 0, 0)));

        write_version(dir.path(), &Version::new(2, 1, 0)).unwrap();
        assert_eq!(read_version(dir.path()), Some(Version::new(2, 1, 0)));
        let text = fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(text.contains("\"x\": 1"));
    }
}
