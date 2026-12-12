//! Release lookup through the GitHub REST API, or in a local folder of release zips (for
//! testing updates without publishing a release).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use serde::Deserialize;

use crate::version::Version;

/// Where releases are published. GitHub redirects renamed repositories, so an old name
/// keeps working too.
pub const DEFAULT_REPO: &str = "swzldev/DDLCDesktop";

const API_TIMEOUT: Duration = Duration::from_secs(30);

/// GitHub refused the request because too many were made (it allows 60 an hour without a
/// token). The command exits with [`RateLimited::EXIT_CODE`] so the app can tell.
#[derive(Debug)]
pub struct RateLimited;

impl RateLimited {
    /// Exit code for a rate-limited check, read by DDLCDesktop (services/updater.rs).
    pub const EXIT_CODE: u8 = 3;
}

impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GitHub's rate limit was reached. Try again in a while (or set GITHUB_TOKEN).")
    }
}

impl std::error::Error for RateLimited {}

#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    pub prerelease: bool,
    /// The release's web page.
    pub page: String,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    /// A web address, or `file:<path>` for a zip in a local releases folder.
    pub url: String,
    pub size: u64,
    /// Lower-case hex SHA-256, when GitHub provides one.
    pub sha256: Option<String>,
}

impl Release {
    /// The install package: `DDLCDesktop-v<version>.zip`, or failing that any
    /// `DDLCDesktop-*.zip` asset.
    pub fn package(&self) -> Option<&Asset> {
        let exact = format!("DDLCDesktop-{}.zip", self.version.tag());
        self.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(&exact))
            .or_else(|| {
                self.assets.iter().find(|a| {
                    let name = a.name.to_ascii_lowercase();
                    name.starts_with("ddlcdesktop-") && name.ends_with(".zip")
                })
            })
    }
}

pub struct GitHub {
    client: Client,
    repo: String,
    token: Option<String>,
    /// Read releases from this folder instead of GitHub.
    local: Option<PathBuf>,
}

impl GitHub {
    pub fn new(repo: &str, local: Option<&Path>) -> Result<Self> {
        let client = Client::builder()
            .user_agent(concat!("DDLCDesktop-Updater/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            // Downloads can take a while; API calls set their own timeout.
            .timeout(None)
            .build()
            .context("Failed to set up the HTTP client")?;
        let token = std::env::var("GITHUB_TOKEN")
            .ok()
            .filter(|t| !t.trim().is_empty());
        Ok(Self {
            client,
            repo: repo.to_string(),
            token,
            local: local.map(Path::to_path_buf),
        })
    }

    /// Where releases come from, for messages.
    fn source(&self) -> String {
        match &self.local {
            Some(dir) => dir.display().to_string(),
            None => self.repo.clone(),
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// All published releases with a version tag, newest first.
    pub fn releases(&self) -> Result<Vec<Release>> {
        if let Some(dir) = &self.local {
            return local_releases(dir);
        }
        let url = format!(
            "https://api.github.com/repos/{}/releases?per_page=100",
            self.repo
        );
        let mut request = self
            .client
            .get(&url)
            .timeout(API_TIMEOUT)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request
            .send()
            .context("Couldn't reach GitHub (are you online?)")?;
        let raw: Vec<RawRelease> = check_status(response, &self.repo)?
            .json()
            .context("GitHub sent an unexpected response")?;

        let mut releases: Vec<Release> = raw
            .into_iter()
            .filter_map(RawRelease::into_release)
            .collect();
        releases.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(releases)
    }

    /// The newest release (stable only unless `include_prerelease`).
    pub fn latest(&self, include_prerelease: bool) -> Result<Release> {
        self.releases()?
            .into_iter()
            .find(|r| include_prerelease || !r.prerelease)
            .with_context(|| format!("No releases found in {}", self.source()))
    }

    pub fn release(&self, version: &Version) -> Result<Release> {
        self.releases()?
            .into_iter()
            .find(|r| &r.version == version)
            .with_context(|| format!("There is no release {} in {}", version.tag(), self.source()))
    }
}

/// The `DDLCDesktop-v<version>.zip` files in `dir`, as releases, newest first. A version
/// with a pre-release part (`2.2.0-test.1`) counts as a pre-release.
fn local_releases(dir: &Path) -> Result<Vec<Release>> {
    let entries = fs::read_dir(dir)
        .with_context(|| format!("Couldn't read releases from {}", dir.display()))?;
    let mut releases = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(version) = name
            .strip_prefix("DDLCDesktop-")
            .and_then(|rest| rest.strip_suffix(".zip"))
            .and_then(|v| Version::parse(v).ok())
        else {
            continue;
        };
        let path = std::path::absolute(entry.path())?;
        releases.push(Release {
            prerelease: version.is_prerelease(),
            version,
            page: dir.display().to_string(),
            assets: vec![Asset {
                url: format!("file:{}", path.display()),
                size: entry.metadata()?.len(),
                sha256: None,
                name,
            }],
        });
    }
    releases.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(releases)
}

fn check_status(response: Response, repo: &str) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    // The primary limit sets the remaining count to 0; secondary limits send retry-after.
    let headers = response.headers();
    let rate_limited = status == StatusCode::TOO_MANY_REQUESTS
        || headers
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0")
        || headers.contains_key("retry-after");
    match status {
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS if rate_limited => {
            Err(RateLimited.into())
        }
        StatusCode::NOT_FOUND => bail!("Repository {repo} was not found on GitHub"),
        _ => bail!("GitHub returned an error: {status}"),
    }
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

impl RawRelease {
    fn into_release(self) -> Option<Release> {
        if self.draft {
            return None;
        }
        let version = Version::parse(&self.tag_name).ok()?;
        Some(Release {
            prerelease: self.prerelease || version.is_prerelease(),
            version,
            page: self.html_url,
            assets: self
                .assets
                .into_iter()
                .map(|a| Asset {
                    sha256: a
                        .digest
                        .as_deref()
                        .and_then(|d| d.strip_prefix("sha256:"))
                        .map(str::to_ascii_lowercase),
                    name: a.name,
                    url: a.browser_download_url,
                    size: a.size,
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_local_releases_folder() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "DDLCDesktop-v2.1.0.zip",
            "DDLCDesktop-v2.2.0-test.1.zip",
            "DDLCDesktop-v2.1.5.zip",
            "notes.txt",
            "DDLCDesktop-latest.zip",
        ] {
            fs::write(dir.path().join(name), b"zip").unwrap();
        }
        let source = GitHub::new(DEFAULT_REPO, Some(dir.path())).unwrap();

        let versions: Vec<String> = source
            .releases()
            .unwrap()
            .iter()
            .map(|r| r.version.to_string())
            .collect();
        assert_eq!(versions, ["2.2.0-test.1", "2.1.5", "2.1.0"]);

        assert_eq!(source.latest(false).unwrap().version, Version::new(2, 1, 5));
        let beta = source.latest(true).unwrap();
        assert!(beta.prerelease);
        let package = beta.package().unwrap();
        assert!(package.url.starts_with("file:"));
        assert_eq!(package.size, 3);
    }

    #[test]
    fn parses_releases_and_finds_package() {
        let json = r#"[
          {"tag_name":"v2.1.0","draft":false,"prerelease":false,"html_url":"h","assets":[
            {"name":"DDLCD-OfflineInstaller-v2.1.0-x64.exe","browser_download_url":"a","size":1,"digest":null},
            {"name":"DDLCDesktop-v2.1.0.zip","browser_download_url":"b","size":2,"digest":"sha256:ABCD"}]},
          {"tag_name":"v3.0.0","draft":true,"assets":[]},
          {"tag_name":"nightly","assets":[]},
          {"tag_name":"v1.0.0-beta","prerelease":true,"assets":[]}
        ]"#;
        let raw: Vec<RawRelease> = serde_json::from_str(json).unwrap();
        let releases: Vec<Release> = raw
            .into_iter()
            .filter_map(RawRelease::into_release)
            .collect();
        assert_eq!(releases.len(), 2);

        let package = releases[0].package().unwrap();
        assert_eq!(package.url, "b");
        assert_eq!(package.sha256.as_deref(), Some("abcd"));
        assert!(releases[1].prerelease);
        assert!(releases[1].package().is_none());
    }
}
