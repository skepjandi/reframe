//! The LGPL gate. A build is accepted only when FFmpeg's own `avutil_license()` says LGPL and
//! its `avutil_configuration()` carries none of the switches that pull in GPL or non-free code.
//! The same checks run on the installed `libavutil` bytes here and on the linked library in
//! `reframe-media`'s tests.

use std::path::Path;

use crate::error::XtaskError;

/// Configure switches that make a build GPL, non-free or otherwise not redistributable.
pub const FORBIDDEN_SWITCHES: &[&str] = &[
    "--enable-gpl",
    "--enable-nonfree",
    "--enable-libx264",
    "--enable-libx265",
    "--enable-libxvid",
    "--enable-libfdk-aac",
    "--enable-libfdk_aac",
    "--enable-libvidstab",
    "--enable-librubberband",
    "--enable-libxavs",
    "--enable-libxavs2",
    "--enable-libdavs2",
    "--enable-libzvbi",
    "--enable-libcdio",
    "--enable-frei0r",
    "--enable-postproc",
    "--enable-decklink",
    "--enable-openssl",
    "--enable-libsmbclient",
    "--enable-libaribcaption",
    "--enable-libaribb24",
];

const LGPL_LICENSES: &[&str] = &["LGPL version 2.1 or later", "LGPL version 3 or later"];

/// Reasons a build is not LGPL-clean; empty when it is.
pub fn license_violations(license: &str, configuration: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !LGPL_LICENSES.contains(&license) {
        out.push(format!("avutil_license() is {license:?}, not LGPL"));
    }
    for switch in configuration.split_whitespace() {
        if FORBIDDEN_SWITCHES.contains(&switch) {
            out.push(format!("configuration contains {switch}"));
        }
    }
    out
}

/// Checks the bytes of an installed `libavutil` (shared library) without loading it.
pub fn library_violations(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut found_lgpl = false;
    for at in find_all(bytes, b"GPL version ") {
        let lgpl = at > 0 && bytes[at - 1] == b'L';
        if lgpl {
            found_lgpl = true;
        } else {
            out.push("library carries a GPL license string".to_owned());
        }
    }
    if !found_lgpl {
        out.push("library carries no LGPL license string".to_owned());
    }
    if !find_all(bytes, b"nonfree and unredistributable").is_empty() {
        out.push("library is marked nonfree and unredistributable".to_owned());
    }
    for switch in FORBIDDEN_SWITCHES {
        let hit = find_all(bytes, switch.as_bytes()).into_iter().any(|at| {
            let end = at + switch.len();
            bytes
                .get(end)
                .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'-' && *b != b'_')
        });
        if hit {
            out.push(format!("library configuration contains {switch}"));
        }
    }
    out
}

fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut hits = Vec::new();
    if needle.is_empty() || haystack.len() < needle.len() {
        return hits;
    }
    let first = needle[0];
    let mut i = 0;
    while i + needle.len() <= haystack.len() {
        match haystack[i..=haystack.len() - needle.len()]
            .iter()
            .position(|b| *b == first)
        {
            None => break,
            Some(offset) => {
                i += offset;
                if &haystack[i..i + needle.len()] == needle {
                    hits.push(i);
                }
                i += 1;
            }
        }
    }
    hits
}

/// Verifies every `libavutil` under `<prefix>/lib` (and `<prefix>/bin` for Windows DLLs).
pub fn verify_prefix(prefix: &Path) -> Result<Vec<String>, XtaskError> {
    let mut checked = Vec::new();
    let mut violations = Vec::new();
    for dir in ["lib", "bin"] {
        let Ok(entries) = std::fs::read_dir(prefix.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_avutil = name.contains("avutil")
                && !name.ends_with(".a")
                && !name.ends_with(".pc")
                && !name.ends_with(".lib")
                && !name.ends_with(".def");
            if !is_avutil || entry.path().is_symlink() {
                continue;
            }
            if !name.contains("-reframe") {
                violations.push(format!("{name}: missing required -reframe build suffix"));
            }
            let bytes = std::fs::read(entry.path()).map_err(|source| XtaskError::Io {
                path: entry.path(),
                source,
            })?;
            violations.extend(
                library_violations(&bytes)
                    .into_iter()
                    .map(|v| format!("{name}: {v}")),
            );
            checked.push(name);
        }
    }
    if checked.is_empty() {
        return Err(XtaskError::NotBuilt(prefix.to_path_buf()));
    }
    if violations.is_empty() {
        Ok(checked)
    } else {
        Err(XtaskError::NotLgpl(violations))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAN_CONF: &str =
        "--prefix=/x --enable-shared --disable-gpl --disable-nonfree --enable-libopus";

    #[test]
    fn clean_build_passes() {
        assert!(license_violations("LGPL version 2.1 or later", CLEAN_CONF).is_empty());
        assert!(license_violations("LGPL version 3 or later", CLEAN_CONF).is_empty());
    }

    #[test]
    fn gpl_and_nonfree_licenses_fail() {
        for license in [
            "GPL version 2 or later",
            "GPL version 3 or later",
            "nonfree and unredistributable",
            "",
        ] {
            assert!(
                !license_violations(license, CLEAN_CONF).is_empty(),
                "{license}"
            );
        }
    }

    #[test]
    fn every_forbidden_switch_fails() {
        for switch in FORBIDDEN_SWITCHES {
            let conf = format!("{CLEAN_CONF} {switch}");
            let v = license_violations("LGPL version 2.1 or later", &conf);
            assert_eq!(v.len(), 1, "{switch}");
            assert!(v[0].contains(switch));
        }
    }

    #[test]
    fn disable_switches_are_not_flagged() {
        let conf = "--disable-gpl --disable-nonfree --disable-libx264 --disable-postproc";
        assert!(license_violations("LGPL version 2.1 or later", conf).is_empty());
    }

    fn library(license: &str, conf: &str) -> Vec<u8> {
        let mut bytes = vec![0u8, 1, 2];
        bytes.extend_from_slice(license.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(conf.as_bytes());
        bytes.push(0);
        bytes
    }

    #[test]
    fn clean_library_bytes_pass() {
        assert!(library_violations(&library("LGPL version 2.1 or later", CLEAN_CONF)).is_empty());
        assert!(library_violations(&library("LGPL version 3 or later", CLEAN_CONF)).is_empty());
    }

    #[test]
    fn gpl_library_bytes_fail() {
        let v = library_violations(&library("GPL version 2 or later", CLEAN_CONF));
        assert!(v.iter().any(|m| m.contains("GPL license")));
        assert!(v.iter().any(|m| m.contains("no LGPL")));
        let v = library_violations(&library(
            "LGPL version 2.1 or later",
            "--enable-gpl --enable-libx264",
        ));
        assert_eq!(v.len(), 2);
        let v = library_violations(&library("nonfree and unredistributable", CLEAN_CONF));
        assert!(v.iter().any(|m| m.contains("nonfree")));
        let both = [
            library("LGPL version 2.1 or later", CLEAN_CONF),
            library("GPL version 3 or later", ""),
        ]
        .concat();
        assert!(!library_violations(&both).is_empty());
    }

    #[test]
    fn switch_prefixes_of_longer_names_are_not_matches() {
        let conf = "--disable-gpl --enable-gplx-thing";
        assert!(library_violations(&library("LGPL version 2.1 or later", conf)).is_empty());
    }

    #[test]
    fn empty_and_tiny_inputs_do_not_panic() {
        assert!(!library_violations(&[]).is_empty());
        assert!(!library_violations(b"G").is_empty());
        assert!(find_all(b"abc", b"").is_empty());
        assert_eq!(find_all(b"aXaXa", b"aX"), vec![0, 2]);
        assert!(find_all(b"abc", b"zzz").is_empty());
    }

    #[test]
    fn verify_prefix_reads_installed_libraries() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            verify_prefix(dir.path()),
            Err(XtaskError::NotBuilt(_))
        ));
        let lib = dir.path().join("lib");
        std::fs::create_dir(&lib).unwrap();
        std::fs::write(
            lib.join("libavutil-reframe.60.dylib"),
            library("LGPL version 2.1 or later", CLEAN_CONF),
        )
        .unwrap();
        std::fs::write(lib.join("libavutil.a"), b"ignored GPL version 2 or later").unwrap();
        assert_eq!(
            verify_prefix(dir.path()).unwrap(),
            ["libavutil-reframe.60.dylib"]
        );
        let unsuffixed = lib.join("libavutil.60.dylib");
        std::fs::write(
            &unsuffixed,
            library("LGPL version 2.1 or later", CLEAN_CONF),
        )
        .unwrap();
        assert!(matches!(
            verify_prefix(dir.path()),
            Err(XtaskError::NotLgpl(v))
                if v.iter().any(|message| message.contains("missing required -reframe"))
        ));
        std::fs::remove_file(unsuffixed).unwrap();
        std::fs::write(
            lib.join("libavutil-reframe.60.dylib"),
            library("GPL version 2 or later", "--enable-gpl"),
        )
        .unwrap();
        match verify_prefix(dir.path()) {
            Err(XtaskError::NotLgpl(v)) => {
                assert!(
                    v.iter()
                        .all(|m| m.starts_with("libavutil-reframe.60.dylib"))
                )
            }
            other => panic!("{other:?}"),
        }
    }
}
