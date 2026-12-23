//! Checksum-pinned downloads. The only network access in the whole repository happens here, at
//! build time, through `curl`, and every archive is verified against `vendor/ffmpeg.toml`.

use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::XtaskError;

pub fn sha256_hex(mut reader: impl Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let mut hex = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

pub fn sha256_file(path: &Path) -> Result<String, XtaskError> {
    let io = |source| XtaskError::Io {
        path: path.to_path_buf(),
        source,
    };
    let file = std::fs::File::open(path).map_err(io)?;
    sha256_hex(file).map_err(io)
}

/// Fails (and deletes nothing) when the file does not hash to `expected`.
pub fn verify_sha256(name: &str, path: &Path, expected: &str) -> Result<(), XtaskError> {
    let actual = sha256_file(path)?;
    if actual == expected {
        Ok(())
    } else {
        Err(XtaskError::ChecksumMismatch {
            name: name.to_owned(),
            expected: expected.to_owned(),
            actual,
        })
    }
}

/// Returns the cached archive when it already matches `sha256`, else downloads it with
/// `curl`, verifies it and aborts (removing the bad file) on a mismatch.
pub fn fetch(
    name: &str,
    url: &str,
    sha256: &str,
    cache: &Path,
) -> Result<std::path::PathBuf, XtaskError> {
    let file_name = format!("{name}--{}", url.rsplit('/').next().unwrap_or(name));
    let dest = cache.join(&file_name);
    if dest.is_file() && verify_sha256(name, &dest, sha256).is_ok() {
        return Ok(dest);
    }
    std::fs::create_dir_all(cache).map_err(|source| XtaskError::Io {
        path: cache.to_path_buf(),
        source,
    })?;
    let part = cache.join(format!("{file_name}.part"));
    crate::build::run(
        crate::build::host_tool("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--retry",
                "3",
                "--connect-timeout",
                "30",
                "--max-time",
                "900",
                "--output",
            ])
            .arg(crate::build::tool_path(&part))
            .arg(url),
    )?;
    if let Err(e) = verify_sha256(name, &part, sha256) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &dest).map_err(|source| XtaskError::Io {
        path: dest.clone(),
        source,
    })?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn hashes_known_vectors() {
        assert_eq!(sha256_hex(&b"abc"[..]).unwrap(), ABC);
        assert_eq!(
            sha256_hex(&b""[..]).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let big = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&big[..]).unwrap(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn verify_accepts_match_and_aborts_on_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.tar");
        std::fs::write(&file, b"abc").unwrap();
        verify_sha256("a", &file, ABC).unwrap();
        let err = verify_sha256("a", &file, &"0".repeat(64)).unwrap_err();
        assert!(matches!(&err, XtaskError::ChecksumMismatch { actual, .. } if actual == ABC));
        assert!(matches!(
            verify_sha256("a", &dir.path().join("missing"), ABC),
            Err(XtaskError::Io { .. })
        ));
    }

    #[test]
    fn fetch_uses_a_matching_cache_without_the_network() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a--a.tar"), b"abc").unwrap();
        let got = fetch("a", "https://127.0.0.1:1/a.tar", ABC, dir.path()).unwrap();
        assert_eq!(got, dir.path().join("a--a.tar"));
    }

    #[test]
    fn fetch_downloads_verifies_and_aborts_on_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("src.tar");
        std::fs::write(&source, b"abc").unwrap();
        let path = source.to_string_lossy().replace('\\', "/");
        let url = format!("file:///{}", path.trim_start_matches('/'));
        let cache = dir.path().join("cache");
        let got = fetch("a", &url, ABC, &cache).unwrap();
        assert_eq!(std::fs::read(got).unwrap(), b"abc");
        let other = dir.path().join("other");
        let err = fetch("a", &url, &"0".repeat(64), &other).unwrap_err();
        assert!(matches!(err, XtaskError::ChecksumMismatch { .. }));
        assert!(!other.join("a--src.tar").exists());
        assert!(!other.join("a--src.tar.part").exists());
    }

    #[test]
    fn fetch_of_an_unreachable_url_fails_and_leaves_no_part_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a--a.tar"), b"stale").unwrap();
        let err = fetch("a", "https://127.0.0.1:1/a.tar", ABC, dir.path());
        assert!(err.is_err());
        assert!(!dir.path().join("a--a.tar.part").exists());
    }
}
