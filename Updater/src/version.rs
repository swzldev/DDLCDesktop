//! Release versions. Tags look like `v2.1.0` or `v1.0.0-beta`; the manifest stores the
//! version without the `v`. Ordering follows semver, so `2.1.0-beta < 2.1.0`.

use std::fmt;
use std::str::FromStr;

use anyhow::{Context, Result};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(semver::Version);

impl Version {
    /// Parses `2.1.0`, `v2.1.0`, `2.1` (missing parts are 0) or `1.0.0-beta`.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let core_end = text.find(['-', '+']).unwrap_or(text.len());
        let (core, rest) = text.split_at(core_end);
        let missing = 2usize.saturating_sub(core.matches('.').count());
        let padded = format!("{core}{}{rest}", ".0".repeat(missing));
        semver::Version::parse(&padded)
            .map(Self)
            .with_context(|| format!("'{text}' is not a valid version"))
    }

    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self(semver::Version::new(major, minor, patch))
    }

    pub fn is_prerelease(&self) -> bool {
        !self.0.pre.is_empty()
    }

    /// The git tag for this version (`v2.1.0`).
    pub fn tag(&self) -> String {
        format!("v{}", self.0)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for Version {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn parses_tags_and_short_forms() {
        assert_eq!(v("v2.1.0"), Version::new(2, 1, 0));
        assert_eq!(v("2.1"), Version::new(2, 1, 0));
        assert_eq!(v(" 3 "), Version::new(3, 0, 0));
        assert_eq!(v("v1.0.0-beta").to_string(), "1.0.0-beta");
        assert_eq!(v("1.0-beta").to_string(), "1.0.0-beta");
        assert!(Version::parse("latest").is_err());
        assert!(Version::parse("").is_err());
    }

    #[test]
    fn orders_like_semver() {
        assert!(v("2.1.0") > v("2.0.9"));
        assert!(v("2.10.0") > v("2.9.0"));
        assert!(v("2.1.0") > v("2.1.0-beta"));
        assert!(v("2.1.0-beta") > v("2.0.0"));
        assert_eq!(v("v2.1.0").tag(), "v2.1.0");
    }
}
