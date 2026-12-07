//! Streams a release asset to disk and checks it against GitHub's size and SHA-256.
//! Assets from a local releases folder (`file:` URLs) are copied the same way.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use sha2::{Digest, Sha256};

use crate::github::Asset;

/// Downloads `asset` to `dest`, calling `progress(done, total)` as bytes arrive.
/// `dest` only appears once the download is complete and verified.
pub fn download(
    client: &Client,
    asset: &Asset,
    dest: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<()> {
    let (mut response, total): (Box<dyn Read>, Option<u64>) = match asset.url.strip_prefix("file:")
    {
        Some(path) => {
            let file = File::open(path).with_context(|| format!("Couldn't open {path}"))?;
            let size = file.metadata()?.len();
            (Box::new(file), Some(size))
        }
        None => {
            let response = client
                .get(&asset.url)
                .header("Accept", "application/octet-stream")
                .send()
                .with_context(|| format!("Couldn't download {}", asset.name))?
                .error_for_status()
                .with_context(|| format!("Couldn't download {}", asset.name))?;
            let total = response
                .content_length()
                .or((asset.size > 0).then_some(asset.size));
            (Box::new(response), total)
        }
    };

    let partial = dest.with_extension("part");
    let mut file = BufWriter::new(
        File::create(&partial).with_context(|| format!("Couldn't create {}", partial.display()))?,
    );
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    progress(0, total);
    loop {
        let n = response
            .read(&mut buf)
            .context("The download was interrupted")?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .context("Couldn't save the download (is the disk full?)")?;
        done += n as u64;
        progress(done, total);
    }
    file.flush()?;
    drop(file);

    if asset.size > 0 && done != asset.size {
        let _ = fs::remove_file(&partial);
        bail!(
            "The download is incomplete ({done} of {} bytes). Please try again.",
            asset.size
        );
    }
    if let Some(expected) = &asset.sha256 {
        let actual = hex(&hasher.finalize());
        if &actual != expected {
            let _ = fs::remove_file(&partial);
            bail!("The download is corrupted (SHA-256 mismatch). Please try again.");
        }
    }
    fs::rename(&partial, dest)?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_encodes() {
        assert_eq!(
            hex(&Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
