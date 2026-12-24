//! The owner's side of signed updates: creating an Ed25519 release key and signing the checksum
//! file of a release. Runs on the owner's computer only; no workflow ever sees the private key.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use reframe_update::signature::{self, PublicKey};
use reframe_update::{UpdateError, Version};

use crate::error::XtaskError;

fn bad(message: impl Into<String>) -> XtaskError {
    XtaskError::ReleaseKey(message.into())
}

fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> XtaskError {
    let path = path.to_path_buf();
    move |source| XtaskError::Io { path, source }
}

fn untrusted(error: UpdateError) -> XtaskError {
    bad(error.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Creates a private key at `path`, which must not exist and must lie outside `repository`, and
/// returns the public key.
pub fn create(path: &Path, repository: &Path) -> Result<PublicKey, XtaskError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let folder = parent.canonicalize().map_err(io_at(parent))?;
    let repository = repository.canonicalize().map_err(io_at(repository))?;
    if folder.starts_with(&repository) {
        return Err(bad("keep the private key outside the repository"));
    }
    let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
        .map_err(|_| bad("the system gave no random numbers"))?;
    let mut file = private_file(path).map_err(io_at(path))?;
    file.write_all(document.as_ref()).map_err(io_at(path))?;
    file.sync_all().map_err(io_at(path))?;
    public_key(&load(path)?)
}

fn private_file(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

fn load(path: &Path) -> Result<Ed25519KeyPair, XtaskError> {
    let bytes = fs::read(path).map_err(io_at(path))?;
    Ed25519KeyPair::from_pkcs8(&bytes)
        .map_err(|_| bad(format!("{} is not a release key", path.display())))
}

fn public_key(pair: &Ed25519KeyPair) -> Result<PublicKey, XtaskError> {
    pair.public_key()
        .as_ref()
        .try_into()
        .map(PublicKey)
        .map_err(|_| bad("the public key has the wrong length"))
}

/// The line for `crates/update/keys/release.txt`.
pub fn list_entry(name: &str, key: PublicKey) -> String {
    format!("{name} {}", hex(&key.0))
}

/// Signs `checksums` as the checksum file of `version` and writes `<checksums>.sig`. Refuses a key
/// missing from `trusted`: no installed app would accept its signature.
pub fn sign(
    key: &Path,
    version: Version,
    checksums: &Path,
    trusted: &[PublicKey],
) -> Result<PathBuf, XtaskError> {
    let text = fs::read(checksums).map_err(io_at(checksums))?;
    let pair = load(key)?;
    let signature = hex(pair
        .sign(&signature::signed_message(version, &text))
        .as_ref());
    signature::verify(version, &text, signature.as_bytes(), trusted).map_err(untrusted)?;
    let mut name = checksums.as_os_str().to_owned();
    name.push(".sig");
    let out = PathBuf::from(name);
    fs::write(&out, format!("{signature}\n")).map_err(io_at(&out))?;
    Ok(out)
}

/// The keys compiled into the app; a release needs the one in use and a spare.
pub fn check_list() -> Result<Vec<PublicKey>, XtaskError> {
    let keys = signature::trusted_keys().map_err(untrusted)?;
    let distinct = keys
        .iter()
        .enumerate()
        .all(|(i, key)| !keys[..i].contains(key));
    if keys.len() < 2 || !distinct {
        return Err(bad(
            "crates/update/keys/release.txt needs two different keys: the one in use and a spare",
        ));
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn a_created_key_signs_what_the_updater_accepts() {
        let dir = tempfile::tempdir().unwrap();
        let repository = tempfile::tempdir().unwrap();
        let key = dir.path().join("release.key");
        let public = create(&key, repository.path()).unwrap();
        let sums = dir.path().join("SHA256SUMS.txt");
        fs::write(&sums, "00ff  Reframe-linux-x86_64.AppImage\n").unwrap();
        let out = sign(&key, version("1.2.0"), &sums, &[public]).unwrap();
        assert_eq!(out, dir.path().join("SHA256SUMS.txt.sig"));
        let signed = fs::read(&out).unwrap();
        let text = fs::read(&sums).unwrap();
        assert!(signature::verify(version("1.2.0"), &text, &signed, &[public]).is_ok());
        assert!(signature::verify(version("1.2.1"), &text, &signed, &[public]).is_err());
        let listed = signature::parse_keys(&list_entry("current", public)).unwrap();
        assert_eq!(listed, [public]);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_a_private_key() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let repository = tempfile::tempdir().unwrap();
        let key = dir.path().join("release.key");
        create(&key, repository.path()).unwrap();
        let mode = fs::metadata(&key).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn keys_are_never_overwritten_or_kept_in_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("crates");
        fs::create_dir(&inside).unwrap();
        assert!(create(&inside.join("release.key"), dir.path()).is_err());
        assert!(!inside.join("release.key").exists());
        let elsewhere = tempfile::tempdir().unwrap();
        let key = elsewhere.path().join("release.key");
        create(&key, dir.path()).unwrap();
        let before = fs::read(&key).unwrap();
        assert!(create(&key, dir.path()).is_err());
        assert_eq!(fs::read(&key).unwrap(), before);
    }

    #[test]
    fn an_untrusted_key_signs_nothing_and_no_error_shows_key_material() {
        let dir = tempfile::tempdir().unwrap();
        let repository = tempfile::tempdir().unwrap();
        let (used, other) = (dir.path().join("a.key"), dir.path().join("b.key"));
        create(&used, repository.path()).unwrap();
        let trusted = create(&other, repository.path()).unwrap();
        let sums = dir.path().join("SHA256SUMS.txt");
        fs::write(&sums, "x").unwrap();
        let error = sign(&used, version("1.2.0"), &sums, &[trusted]).unwrap_err();
        assert!(!dir.path().join("SHA256SUMS.txt.sig").exists());
        let private = hex(&fs::read(&used).unwrap());
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains(&private[32..96]), "{text}");
        }
        fs::write(&used, "not a key").unwrap();
        assert!(sign(&used, version("1.2.0"), &sums, &[trusted]).is_err());
    }
}
