# DDLC Desktop Updater

Installs and updates DDLCDesktop from its GitHub releases (`swzldev2/DDLCDesktop`). Written
in Rust; it replaces the original C++ updater and keeps the same `check` / `upgrade`
contract with the app.

## Build

```
cargo build --release
```

The binary is `target/release/Updater.exe`. Ship it next to `DDLCDesktop.exe`.

## Usage

```
Updater                       show the installed and latest versions
Updater check [--json]        exit 0 = up to date, 1 = update available, 2 = error
Updater upgrade               install the latest release if it is newer
Updater install [VERSION]     install a given release (or the latest); -y skips the
                              reinstall/downgrade question; --file ZIP installs a
                              downloaded package
Updater list                  list releases and which can be installed

Global options:
  --dir DIR       install folder (default: the updater's folder if DDLCDesktop is
                  there, else the current folder)
  --repo O/N      repository to install from
  --prerelease    consider pre-releases
  --restart       start DDLCDesktop afterwards, whether or not anything was installed
```

Set `GITHUB_TOKEN` to raise GitHub's API rate limit if needed.

The app runs `Updater check` hidden at startup. When the user accepts the update it runs
`Updater upgrade --restart` in a new console window and quits.

## Release packages

A release is installable when its tag is a version (`v2.2.0`) of at least 2.0.0 and it has
an asset named `DDLCDesktop-v<version>.zip`. The zip holds the install folder's contents,
either at its root or inside one top-level folder. GitHub's SHA-256 digest for the asset is
checked after downloading.

## How an update is applied

1. The package is downloaded to `%TEMP%\DDLCDesktop-update-<version>\` and checked against
   the asset's size and SHA-256.
2. It is unpacked there. Entries that would land outside that folder are rejected.
3. The updater waits (up to a minute) for DDLCDesktop to close.
4. Each file in the install folder that the package replaces is moved to `.update-backup\`,
   then the new file is copied in. If any step fails, every moved file is put back, so the
   previous version stays intact.
5. `manifest.json` records the new version. The temporary folder is deleted, and
   `.update-backup\` is deleted too, or on the next run if it still holds the updater that
   was running.

User data is never overwritten, even if a package contains it: `config.json`, `log.txt`
and `data/`. Files the package doesn't contain are left alone.

Moving files instead of overwriting them lets the updater replace its own running
executable. So unlike the C++ version, it needs no batch script.

## Changes from the C++ updater

- It finds the install folder from its own location, not the current directory.
- It uses the renamed repository directly and follows GitHub redirects.
- It verifies downloads with SHA-256 and rolls back if the install fails.
- It waits for DDLCDesktop to really exit. The old script waited on the wrong process.
- It never blocks on a prompt when there's no terminal. A reinstall or downgrade needs
  `-y` instead.
- It shows a progress bar. In its own window it waits for Enter after an error, so the
  message can be read.
- `check` exits with 2 on errors, instead of reporting "no update".
- It uses semver ordering, so `2.1.0-beta < 2.1.0`, and adds the `list`, `--file`,
  `--json` and `--prerelease` options.
- It uses no curl, libzip or zlib DLLs. It is a single executable.
