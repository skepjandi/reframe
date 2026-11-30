//! `MAJOR.MINOR.PATCH` versions, as the workspace version and the `v<version>` release tags write
//! them. Pre-release and build suffixes are refused: a release the updater does not understand is
//! never offered.

use std::fmt;
use std::str::FromStr;

use crate::error::UpdateError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl FromStr for Version {
    type Err = UpdateError;

    /// Accepts `1.2.3` and `v1.2.3`.
    fn from_str(text: &str) -> Result<Version, UpdateError> {
        let bad = || UpdateError::Release(format!("`{text}` is not a MAJOR.MINOR.PATCH version"));
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut next = || {
            let part = parts.next()?;
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse::<u32>().ok()).flatten()
        };
        let (major, minor, patch) = (next(), next(), next());
        match (major, minor, patch, parts.next()) {
            (Some(major), Some(minor), Some(patch), None) => Ok(Version {
                major,
                minor,
                patch,
            }),
            _ => Err(bad()),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn parses_with_and_without_the_tag_prefix() {
        assert_eq!(v("1.2.3"), v("v1.2.3"));
        assert_eq!(v("v10.0.42").to_string(), "10.0.42");
    }

    #[test]
    fn orders_numerically_not_textually() {
        assert!(v("1.10.0") > v("1.9.9"));
        assert!(v("2.0.0") > v("1.99.99"));
        assert!(v("1.0.1") > v("1.0.0"));
    }

    #[test]
    fn refuses_anything_but_three_plain_numbers() {
        for bad in [
            "",
            "v",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.3-rc1",
            "1.2.3+b",
            "-1.2.3",
            "+1.2.3",
            "1..3",
            " 1.2.3",
            "99999999999.0.0",
            "vv1.2.3",
        ] {
            assert!(bad.parse::<Version>().is_err(), "{bad:?}");
        }
    }
}
