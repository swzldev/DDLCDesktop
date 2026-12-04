//! Unpacking release packages (`DDLCDesktop-v<version>.zip`).

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::install::APP_EXE;
use crate::manifest;
use crate::version::Version;

/// An unpacked release.
#[derive(Debug)]
pub struct Package {
    /// The folder holding the app (the zip root, or its single top-level folder).
    pub root: PathBuf,
    /// Every file in the package, relative to `root`.
    pub files: Vec<PathBuf>,
}

impl Package {
    /// The version the package's own manifest claims, if it has one.
    pub fn version(&self) -> Option<Version> {
        manifest::read_version(&self.root)
    }
}

/// Unpacks `zip_path` into `out_dir` (which should be empty). Entries that would land
/// outside `out_dir` are rejected.
pub fn extract(zip_path: &Path, out_dir: &Path) -> Result<Package> {
    let file =
        File::open(zip_path).with_context(|| format!("Couldn't open {}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).context("The update package is not a valid zip file")?;
    fs::create_dir_all(out_dir)?;

    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .context("The update package is damaged")?;
        let Some(rel) = entry.enclosed_name() else {
            bail!(
                "The update package contains an unsafe path: {}",
                entry.name().unwrap_or_default()
            );
        };
        let path = out_dir.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out =
            File::create(&path).with_context(|| format!("Couldn't write {}", path.display()))?;
        io::copy(&mut entry, &mut out)
            .with_context(|| format!("Couldn't unpack {}", rel.display()))?;
        files.push(rel);
    }

    locate_app(out_dir, files)
}

/// Finds the app inside the unpacked files: either at the top level or inside one
/// wrapping folder.
fn locate_app(out_dir: &Path, files: Vec<PathBuf>) -> Result<Package> {
    let is_app = |p: &Path| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(APP_EXE))
    };
    let Some(app) = files
        .iter()
        .filter(|f| is_app(f))
        .min_by_key(|f| f.components().count())
    else {
        bail!("The update package doesn't contain {APP_EXE}");
    };
    let prefix = app.parent().unwrap_or(Path::new("")).to_path_buf();
    let files = files
        .into_iter()
        .filter_map(|f| f.strip_prefix(&prefix).ok().map(Path::to_path_buf))
        .collect();
    Ok(Package {
        root: out_dir.join(prefix),
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in entries {
            if name.ends_with('/') {
                zip.add_directory(*name, options).unwrap();
            } else {
                zip.start_file(*name, options).unwrap();
                zip.write_all(data).unwrap();
            }
        }
        zip.finish().unwrap();
    }

    #[test]
    fn flat_package() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("p.zip");
        make_zip(
            &zip,
            &[
                ("assets/", b""),
                (APP_EXE, b"app"),
                ("manifest.json", br#"{"version":"2.2.0"}"#),
                ("sub/x.txt", b"x"),
            ],
        );
        let pkg = extract(&zip, &dir.path().join("out")).unwrap();
        assert_eq!(pkg.root, dir.path().join("out"));
        assert_eq!(pkg.files.len(), 3);
        assert_eq!(pkg.version(), Some(Version::new(2, 2, 0)));
        assert!(pkg.root.join("sub/x.txt").is_file());
    }

    #[test]
    fn wrapped_package() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("p.zip");
        let app = format!("DDLCDesktop/{APP_EXE}");
        make_zip(
            &zip,
            &[
                (&app, b"app"),
                ("DDLCDesktop/a.dll", b"a"),
                ("README.txt", b"r"),
            ],
        );
        let pkg = extract(&zip, &dir.path().join("out")).unwrap();
        assert_eq!(pkg.root, dir.path().join("out").join("DDLCDesktop"));
        let mut files = pkg.files.clone();
        files.sort();
        assert_eq!(files, [PathBuf::from(APP_EXE), PathBuf::from("a.dll")]);
    }

    #[test]
    fn rejects_packages_without_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("p.zip");
        make_zip(&zip, &[("other.exe", b"x")]);
        assert!(extract(&zip, &dir.path().join("out")).is_err());
    }
}
