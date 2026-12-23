//! `vendor/ffmpeg.toml`: the pinned sources. Every archive has a URL and a SHA-256; a build
//! aborts when the download does not match.

use std::collections::HashSet;

use serde::Deserialize;

use crate::error::XtaskError;

/// Licenses a bundled component may carry. FFmpeg itself is LGPL; the codec libraries are
/// permissive, or LGPL for LAME.
pub const ALLOWED_LICENSES: &[&str] = &[
    "LGPL-2.1-or-later",
    "LGPL-2.0-or-later",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "MIT",
    "Apache-2.0",
    "Zlib",
    "ISC",
];

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub ffmpeg: Source,
    #[serde(default)]
    pub lib: Vec<Lib>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Source {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub license: String,
    /// Directory the archive extracts to.
    pub dir: String,
    /// Files in the archive that carry the licence texts, relative to its top directory.
    pub license_files: Vec<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BuildKind {
    Autotools,
    Cmake,
    Make,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Lib {
    pub name: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub license: String,
    /// Directory the archive extracts to.
    pub dir: String,
    /// Files in the archive that carry the licence texts, relative to its top directory.
    pub license_files: Vec<String>,
    pub build: BuildKind,
    #[serde(default)]
    pub args: Vec<String>,
    /// The FFmpeg `configure` switch that links this library.
    pub ffmpeg_flag: String,
    pub why: String,
    /// Cross targets the library is not built for, each with the reason (its `ffmpeg_flag` is
    /// dropped for those builds). Empty while every library cross-builds.
    #[serde(default)]
    pub skip: std::collections::BTreeMap<String, String>,
}

impl Lib {
    /// `Some(reason)` when `target` is in the skip list.
    pub fn skipped_on(&self, target: &str) -> Option<String> {
        self.skip.get(target).cloned()
    }
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, XtaskError> {
        let manifest: Manifest =
            toml::from_str(text).map_err(|e| XtaskError::Manifest(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), XtaskError> {
        check_source(
            "ffmpeg",
            &self.ffmpeg.version,
            &self.ffmpeg.url,
            &self.ffmpeg.sha256,
            &self.ffmpeg.license,
            &self.ffmpeg.dir,
            &self.ffmpeg.license_files,
        )?;
        let mut names = HashSet::new();
        for lib in &self.lib {
            check_source(
                &lib.name,
                &lib.version,
                &lib.url,
                &lib.sha256,
                &lib.license,
                &lib.dir,
                &lib.license_files,
            )?;
            if !names.insert(lib.name.as_str()) {
                return Err(bad(format!("duplicate library {}", lib.name)));
            }
            if !lib.ffmpeg_flag.starts_with("--enable-") {
                return Err(bad(format!(
                    "{}: ffmpeg_flag must be an --enable- switch",
                    lib.name
                )));
            }
            if lib.why.trim().is_empty() {
                return Err(bad(format!("{}: why must say what it is for", lib.name)));
            }
        }

        for lib in &self.lib {
            for target in lib.skip.keys() {
                if !crate::platform::is_supported_cross_target(target) {
                    return Err(bad(format!(
                        "{}: skip target {target} is not a cross-buildable target",
                        lib.name
                    )));
                }
            }
        }
        Ok(())
    }
}

fn bad(message: String) -> XtaskError {
    XtaskError::Manifest(message)
}

fn unsafe_archive_path(file: &str) -> bool {
    file.is_empty()
        || file.starts_with('/')
        || file.split('/').any(|part| part.is_empty() || part == "..")
}

fn check_source(
    name: &str,
    version: &str,
    url: &str,
    sha256: &str,
    license: &str,
    dir: &str,
    license_files: &[String],
) -> Result<(), XtaskError> {
    if name.is_empty() || version.is_empty() || dir.is_empty() {
        return Err(bad(format!("{name}: name, version and dir are required")));
    }
    if !url.starts_with("https://") {
        return Err(bad(format!("{name}: url must be https")));
    }
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(bad(format!(
            "{name}: sha256 must be 64 lowercase hex digits"
        )));
    }
    if !ALLOWED_LICENSES.contains(&license) {
        return Err(bad(format!("{name}: license {license} is not allowed")));
    }
    if license_files.is_empty() || license_files.iter().any(|file| unsafe_archive_path(file)) {
        return Err(bad(format!(
            "{name}: license_files must be relative paths inside the archive"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
[ffmpeg]
version = "9.1"
url = "https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz"
sha256 = "1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"
license = "LGPL-2.1-or-later"
dir = "ffmpeg-9.1"
license_files = ["COPYING.LGPLv2.1"]

[[lib]]
name = "opus"
version = "1.5.2"
url = "https://downloads.xiph.org/releases/opus/opus-1.5.2.tar.gz"
sha256 = "65c1d2f78b9f2fb20082c38cbe47c951ad5839345876e46941612ee87f9a7ce1"
license = "BSD-3-Clause"
dir = "opus-1.5.2"
license_files = ["COPYING"]
build = "autotools"
args = ["--disable-doc"]
ffmpeg_flag = "--enable-libopus"
why = "Opus encode"
"#;

    fn err(text: &str) -> String {
        Manifest::parse(text).unwrap_err().to_string()
    }

    #[test]
    fn parses_a_good_manifest() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.ffmpeg.version, "9.1");
        assert_eq!(m.lib[0].build, BuildKind::Autotools);
        assert_eq!(m.lib[0].args, ["--disable-doc"]);
    }

    #[test]
    fn libs_are_optional() {
        let head = GOOD.split("[[lib]]").next().unwrap();
        assert!(Manifest::parse(head).unwrap().lib.is_empty());
    }

    #[test]
    fn rejects_garbage_and_missing_fields() {
        assert!(err("not toml [[").starts_with("manifest:"));
        assert!(err("").starts_with("manifest:"));
        assert!(err(&GOOD.replace("version = \"9.1\"", "")).starts_with("manifest:"));
    }

    #[test]
    fn rejects_bad_hashes_urls_and_licenses() {
        assert!(err(&GOOD.replace("1a4d394a", "1A4D394A")).contains("lowercase hex"));
        assert!(err(&GOOD.replace("1a4d394ae63d", "1a4d")).contains("64"));
        assert!(err(&GOOD.replace("https://ffmpeg", "http://ffmpeg")).contains("https"));
        assert!(
            err(&GOOD.replace("LGPL-2.1-or-later", "GPL-3.0-or-later")).contains("not allowed")
        );
        assert!(err(&GOOD.replace("BSD-3-Clause", "AGPL-3.0")).contains("not allowed"));
    }

    #[test]
    fn rejects_empty_fields_flags_and_duplicates() {
        assert!(err(&GOOD.replace("dir = \"ffmpeg-9.1\"", "dir = \"\"")).contains("required"));
        assert!(err(&GOOD.replace("--enable-libopus", "--disable-libopus")).contains("--enable-"));
        assert!(err(&GOOD.replace("Opus encode", "  ")).contains("why"));
        let dup = format!(
            "{GOOD}{}",
            GOOD.split("\n[[lib]]")
                .nth(1)
                .map_or(String::new(), |t| format!("\n[[lib]]{t}"))
        );
        assert!(err(&dup).contains("duplicate"));
    }

    #[test]
    fn skip_lists_accept_only_cross_targets_and_carry_their_reason() {
        let with_skip =
            |target: &str| format!("{GOOD}\n[lib.skip]\n\"{target}\" = \"needs meson here\"\n");
        let manifest = Manifest::parse(&with_skip("x86_64-apple-ios")).unwrap();
        let lib = manifest.lib.first().unwrap();
        assert_eq!(
            lib.skipped_on("x86_64-apple-ios").as_deref(),
            Some("needs meson here")
        );
        assert!(lib.skipped_on("aarch64-apple-darwin").is_none());
        assert!(Manifest::parse(&with_skip("x86_64-pc-windows-msvc")).is_err());
    }

    #[test]
    fn the_checked_in_manifest_is_valid() {
        let text = include_str!("../../../vendor/ffmpeg.toml");
        let m = Manifest::parse(text).unwrap();
        assert!(!m.lib.is_empty());
        assert!(
            m.lib
                .iter()
                .all(|l| ALLOWED_LICENSES.contains(&l.license.as_str()))
        );
    }
}
