//! What the updater believes about a GitHub release. The JSON from the API is untrusted: only the
//! tag, the draft and prerelease flags, the asset sizes and the notes are read from it. Every URL
//! the updater later fetches is built here from the pinned repository and the validated tag, never
//! copied from the response.

use serde::Deserialize;

use crate::error::{Result, UpdateError};
use crate::version::Version;

/// The release API the updater asks. `/latest` skips drafts and pre-releases.
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/skepjandi/reframe/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/skepjandi/reframe/releases/download/";
/// The checksum file the release workflow publishes next to the packages.
pub const CHECKSUMS_ASSET: &str = "SHA256SUMS.txt";
/// The signature over it, made by the owner after the packages were built.
pub const SIGNATURE_ASSET: &str = "SHA256SUMS.txt.sig";

/// Largest release JSON read (2 MiB).
pub const MAX_RELEASE_BYTES: u64 = 2 * 1024 * 1024;
/// Largest checksum file read (64 KiB).
pub const MAX_CHECKSUMS_BYTES: u64 = 64 * 1024;
/// Largest signature file read.
pub const MAX_SIGNATURE_BYTES: u64 = 256;
/// Largest package downloaded (1 GiB).
pub const MAX_PACKAGE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_NOTES_CHARS: usize = 2000;

/// The desktop builds GitHub Releases carry. macOS, iOS and Android ship only through their
/// stores and have no variant here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    WindowsX64,
    LinuxX64,
}

impl Platform {
    /// The platform this binary runs on, or `None` for a store-distributed one.
    pub const fn current() -> Option<Platform> {
        if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Some(Platform::WindowsX64)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Platform::LinuxX64)
        } else {
            None
        }
    }

    /// The release asset for this platform; the landing page links the same names.
    pub const fn asset_name(self) -> &'static str {
        match self {
            Platform::WindowsX64 => "Reframe-windows-x86_64.zip",
            Platform::LinuxX64 => "Reframe-linux-x86_64.AppImage",
        }
    }
}

/// The package file to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: &'static str,
    pub url: String,
    pub size: u64,
}

/// A newer release the user can install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    /// The release notes, shortened for display.
    pub notes: String,
    pub asset: Asset,
    pub checksums_url: String,
    pub signature_url: String,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    size: u64,
}

fn release_error(message: impl Into<String>) -> UpdateError {
    UpdateError::Release(message.into())
}

/// The offer for `platform` in the latest-release JSON, or `None` when nothing newer than
/// `current` is published.
///
/// # Errors
/// [`UpdateError::Release`] for malformed JSON, a tag that is not `v<MAJOR.MINOR.PATCH>`, or a
/// newer release that lacks this platform's package, the checksum file or its signature.
pub fn parse_offer(json: &[u8], current: Version, platform: Platform) -> Result<Option<Offer>> {
    let release: ApiRelease =
        serde_json::from_slice(json).map_err(|e| release_error(e.to_string()))?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let version: Version = release.tag_name.parse()?;
    if release.tag_name != format!("v{version}") {
        return Err(release_error(format!(
            "tag `{}` is not v<version>",
            release.tag_name
        )));
    }
    if version <= current {
        return Ok(None);
    }
    let name = platform.asset_name();
    let package = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| release_error(format!("v{version} has no {name}")))?;
    if package.size == 0 || package.size > MAX_PACKAGE_BYTES {
        return Err(release_error(format!("{name} has an unusable size")));
    }
    for required in [CHECKSUMS_ASSET, SIGNATURE_ASSET] {
        if !release.assets.iter().any(|a| a.name == required) {
            return Err(release_error(format!("v{version} has no {required}")));
        }
    }
    let tag = &release.tag_name;
    Ok(Some(Offer {
        version,
        notes: release
            .body
            .unwrap_or_default()
            .trim()
            .chars()
            .take(MAX_NOTES_CHARS)
            .collect(),
        asset: Asset {
            name,
            url: format!("{DOWNLOAD_PREFIX}{tag}/{name}"),
            size: package.size,
        },
        checksums_url: format!("{DOWNLOAD_PREFIX}{tag}/{CHECKSUMS_ASSET}"),
        signature_url: format!("{DOWNLOAD_PREFIX}{tag}/{SIGNATURE_ASSET}"),
    }))
}

/// The lower-case SHA-256 the checksum file (`sha256sum` format) lists for `name`.
pub fn checksum_for(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (hash, file) = line.split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        let valid = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        (valid && file == name).then(|| hash.to_ascii_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current() -> Version {
        "1.0.0".parse().unwrap()
    }

    fn release(tag: &str, extra: &str, assets: &[(&str, u64)]) -> Vec<u8> {
        let assets: Vec<String> = assets
            .iter()
            .map(|(n, s)| format!(r#"{{"name":"{n}","size":{s},"browser_download_url":"https://evil.example/{n}"}}"#))
            .collect();
        format!(
            r#"{{"tag_name":"{tag}","body":"notes","assets":[{}]{extra}}}"#,
            assets.join(",")
        )
        .into_bytes()
    }

    const FULL: &[(&str, u64)] = &[
        ("Reframe-windows-x86_64.zip", 100),
        ("Reframe-linux-x86_64.AppImage", 200),
        ("SHA256SUMS.txt", 300),
        ("SHA256SUMS.txt.sig", 128),
    ];

    #[test]
    fn a_newer_release_yields_urls_built_from_the_pinned_repository() {
        let json = release("v1.1.0", "", FULL);
        let offer = parse_offer(&json, current(), Platform::LinuxX64)
            .unwrap()
            .unwrap();
        assert_eq!(offer.version.to_string(), "1.1.0");
        assert_eq!(offer.asset.size, 200);
        assert_eq!(
            offer.asset.url,
            "https://github.com/skepjandi/reframe/releases/download/v1.1.0/Reframe-linux-x86_64.AppImage"
        );
        assert_eq!(
            offer.checksums_url,
            "https://github.com/skepjandi/reframe/releases/download/v1.1.0/SHA256SUMS.txt"
        );
        assert_eq!(offer.signature_url, format!("{}.sig", offer.checksums_url));
        assert_eq!(offer.notes, "notes");
    }

    #[test]
    fn each_platform_picks_its_own_package() {
        let json = release("v1.1.0", "", FULL);
        let offer = parse_offer(&json, current(), Platform::WindowsX64)
            .unwrap()
            .unwrap();
        assert_eq!(offer.asset.name, "Reframe-windows-x86_64.zip");
        assert_eq!(offer.asset.size, 100);
    }

    #[test]
    fn the_same_or_an_older_version_is_not_an_update() {
        for tag in ["v1.0.0", "v0.9.9"] {
            let json = release(tag, "", FULL);
            assert_eq!(
                parse_offer(&json, current(), Platform::LinuxX64).unwrap(),
                None
            );
        }
    }

    #[test]
    fn drafts_and_prereleases_are_never_offered() {
        for extra in [r#","draft":true"#, r#","prerelease":true"#] {
            let json = release("v2.0.0", extra, FULL);
            assert_eq!(
                parse_offer(&json, current(), Platform::LinuxX64).unwrap(),
                None
            );
        }
    }

    #[test]
    fn a_newer_release_missing_the_package_or_checksums_is_an_error() {
        let no_package = release(
            "v1.1.0",
            "",
            &[("SHA256SUMS.txt", 3), ("Reframe-windows-x86_64.zip", 1)],
        );
        assert!(parse_offer(&no_package, current(), Platform::LinuxX64).is_err());
        let no_sums = release("v1.1.0", "", &[("Reframe-linux-x86_64.AppImage", 1)]);
        assert!(parse_offer(&no_sums, current(), Platform::LinuxX64).is_err());
        let unsigned = release("v1.1.0", "", &FULL[..3]);
        let error = parse_offer(&unsigned, current(), Platform::LinuxX64).unwrap_err();
        assert!(error.to_string().contains("SHA256SUMS.txt.sig"), "{error}");
    }

    #[test]
    fn hostile_tags_sizes_and_json_are_refused() {
        for tag in ["1.1.0", "v1.1", "v1.1.0-rc1", "v1.1.0/../../x", "latest"] {
            let json = release(tag, "", FULL);
            assert!(
                parse_offer(&json, current(), Platform::LinuxX64).is_err(),
                "{tag}"
            );
        }
        let huge = release(
            "v1.1.0",
            "",
            &[
                ("Reframe-linux-x86_64.AppImage", u64::MAX),
                ("SHA256SUMS.txt", 1),
                ("SHA256SUMS.txt.sig", 1),
            ],
        );
        assert!(parse_offer(&huge, current(), Platform::LinuxX64).is_err());
        let empty = release(
            "v1.1.0",
            "",
            &[
                ("Reframe-linux-x86_64.AppImage", 0),
                ("SHA256SUMS.txt", 1),
                ("SHA256SUMS.txt.sig", 1),
            ],
        );
        assert!(parse_offer(&empty, current(), Platform::LinuxX64).is_err());
        for junk in ["", "{", "[]", "null", r#"{"tag_name":5}"#] {
            assert!(
                parse_offer(junk.as_bytes(), current(), Platform::LinuxX64).is_err(),
                "{junk:?}"
            );
        }
    }

    #[test]
    fn long_notes_are_cut() {
        let long = "x".repeat(10_000);
        let json = format!(
            r#"{{"tag_name":"v1.1.0","body":"{long}","assets":[{{"name":"Reframe-linux-x86_64.AppImage","size":1}},{{"name":"SHA256SUMS.txt","size":1}},{{"name":"SHA256SUMS.txt.sig","size":1}}]}}"#
        );
        let offer = parse_offer(json.as_bytes(), current(), Platform::LinuxX64)
            .unwrap()
            .unwrap();
        assert_eq!(offer.notes.chars().count(), MAX_NOTES_CHARS);
    }

    #[test]
    fn checksum_lines_match_by_exact_name() {
        let hash = "ab".repeat(32);
        let upper = "CD".repeat(32);
        let text = format!(
            "{hash}  Reframe-linux-x86_64.AppImage\n{upper} *Reframe-windows-x86_64.zip\nnot-a-hash  other\n"
        );
        assert_eq!(
            checksum_for(&text, "Reframe-linux-x86_64.AppImage"),
            Some(hash)
        );
        assert_eq!(
            checksum_for(&text, "Reframe-windows-x86_64.zip"),
            Some("cd".repeat(32))
        );
        assert_eq!(checksum_for(&text, "other"), None);
        assert_eq!(checksum_for(&text, "Reframe-linux"), None);
        assert_eq!(checksum_for("", "x"), None);
    }
}
