//! The two network-facing operations: looking for a newer release and installing it. Both take the
//! transport as a parameter, so tests run them against canned responses.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::{Result, UpdateError};
use crate::fetch::{self, Fetch};
use crate::install::Target;
use crate::release::{
    CHECKSUMS_ASSET, LATEST_RELEASE_URL, MAX_CHECKSUMS_BYTES, MAX_RELEASE_BYTES,
    MAX_SIGNATURE_BYTES, Offer, Platform, SIGNATURE_ASSET, checksum_for, parse_offer,
};
use crate::signature::{self, PublicKey};
use crate::version::Version;

/// The newer release for `platform`, or `None` when `current` is the latest.
pub fn check(fetch: &dyn Fetch, current: Version, platform: Platform) -> Result<Option<Offer>> {
    let json = fetch::get(
        fetch,
        LATEST_RELEASE_URL,
        "the release data",
        MAX_RELEASE_BYTES,
    )?;
    parse_offer(&json, current, platform)
}

/// Checks that a trusted key signed the release's `SHA256SUMS.txt` for the offered version,
/// downloads the offer's package, checks it against that file and installs it. `progress` receives
/// the bytes downloaded so far. Nothing is downloaded without a valid signature and nothing is
/// installed unless the checksum matches; the downloaded file never outlives the call.
pub fn apply(
    fetch: &dyn Fetch,
    offer: &Offer,
    target: &Target,
    progress: &mut dyn FnMut(u64),
) -> Result<()> {
    apply_trusting(&signature::trusted_keys()?, fetch, offer, target, progress)
}

fn apply_trusting(
    keys: &[PublicKey],
    fetch: &dyn Fetch,
    offer: &Offer,
    target: &Target,
    progress: &mut dyn FnMut(u64),
) -> Result<()> {
    let sums = fetch::get(
        fetch,
        &offer.checksums_url,
        CHECKSUMS_ASSET,
        MAX_CHECKSUMS_BYTES,
    )?;
    let signed = fetch::get(
        fetch,
        &offer.signature_url,
        SIGNATURE_ASSET,
        MAX_SIGNATURE_BYTES,
    )?;
    signature::verify(offer.version, &sums, &signed, keys)?;
    let expected =
        checksum_for(&String::from_utf8_lossy(&sums), offer.asset.name).ok_or_else(|| {
            UpdateError::Release(format!(
                "{CHECKSUMS_ASSET} does not list {}",
                offer.asset.name
            ))
        })?;

    let dir = target.download_dir();
    fs::create_dir_all(&dir).map_err(|e| UpdateError::io(dir.display().to_string(), e))?;
    let part = dir.join(format!(".{}.part", offer.asset.name));
    let result = download_verified(fetch, offer, &expected, &part, progress)
        .and_then(|()| target.install(&part));
    let _ = fs::remove_file(&part);
    target.discard_staging();
    result
}

fn download_verified(
    fetch: &dyn Fetch,
    offer: &Offer,
    expected: &str,
    part: &Path,
    progress: &mut dyn FnMut(u64),
) -> Result<()> {
    let io_err = |e| UpdateError::io(part.display().to_string(), e);
    let mut body = fetch.open(&offer.asset.url)?.take(offer.asset.size + 1);
    let mut file = File::create(part).map_err(io_err)?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = body
            .read(&mut buffer)
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > offer.asset.size {
            return Err(UpdateError::TooLarge {
                what: offer.asset.name,
                limit: offer.asset.size,
            });
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(io_err)?;
        progress(total);
    }
    file.sync_all().map_err(io_err)?;
    let actual: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if total == offer.asset.size && actual == expected {
        Ok(())
    } else {
        Err(UpdateError::ChecksumMismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::fake::Fake;
    use crate::release::Asset;
    use crate::signature::testing::Signer;

    /// `apply` as a build that trusts only the test signer.
    fn apply(
        fetch: &dyn Fetch,
        offer: &Offer,
        target: &Target,
        progress: &mut dyn FnMut(u64),
    ) -> Result<()> {
        apply_trusting(&[Signer::new(1).public()], fetch, offer, target, progress)
    }

    fn serve(fake: Fake, signer: &Signer, version: &str, sums: &str) -> Fake {
        let signature = signer.sign(version.parse().unwrap(), sums.as_bytes());
        fake.with("https://dl/sums", sums)
            .with("https://dl/sums.sig", signature)
    }

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn offer(package: &[u8]) -> Offer {
        Offer {
            version: "1.1.0".parse().unwrap(),
            notes: String::new(),
            asset: Asset {
                name: "Reframe-linux-x86_64.AppImage",
                url: "https://dl/app".into(),
                size: package.len() as u64,
            },
            checksums_url: "https://dl/sums".into(),
            signature_url: "https://dl/sums.sig".into(),
        }
    }

    fn setup(package: &[u8], served: &[u8], sums_hash: &str) -> (tempfile::TempDir, Target, Fake) {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("Reframe.AppImage");
        fs::write(&image, "old image").unwrap();
        let sums = format!("{sums_hash}  {}\n", offer(package).asset.name);
        let fake = serve(
            Fake::default().with("https://dl/app", served),
            &Signer::new(1),
            "1.1.0",
            &sums,
        );
        (dir, Target::AppImage(image), fake)
    }

    fn contents(dir: &tempfile::TempDir) -> String {
        fs::read_to_string(dir.path().join("Reframe.AppImage")).unwrap()
    }

    fn leftovers(dir: &tempfile::TempDir) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_verified_package_is_installed_and_progress_reaches_the_size() {
        let package = b"new image bytes";
        let (dir, target, fake) = setup(package, package, &sha(package));
        let mut seen = 0;
        apply(&fake, &offer(package), &target, &mut |n| seen = n).unwrap();
        assert_eq!(contents(&dir), "new image bytes");
        assert_eq!(seen, package.len() as u64);
        assert_eq!(leftovers(&dir), ["Reframe.AppImage"]);
    }

    #[test]
    fn a_tampered_download_is_rejected_and_the_old_install_survives() {
        let package = b"new image bytes";
        let (dir, target, fake) = setup(package, b"evil image byte", &sha(package));
        let error = apply(&fake, &offer(package), &target, &mut |_| ()).unwrap_err();
        assert!(matches!(error, UpdateError::ChecksumMismatch), "{error}");
        assert_eq!(contents(&dir), "old image");
        assert_eq!(leftovers(&dir), ["Reframe.AppImage"]);
    }

    #[test]
    fn a_download_longer_or_shorter_than_published_is_rejected() {
        let package = b"new image bytes";
        for served in [&b"new image bytes plus a tail"[..], b"new image"] {
            let (dir, target, fake) = setup(package, served, &sha(served));
            assert!(apply(&fake, &offer(package), &target, &mut |_| ()).is_err());
            assert_eq!(contents(&dir), "old image");
            assert_eq!(leftovers(&dir), ["Reframe.AppImage"]);
        }
    }

    #[test]
    fn a_missing_checksum_entry_stops_before_downloading() {
        let package = b"new image bytes";
        let (dir, target, _) = setup(package, package, &sha(package));
        let fake = serve(
            Fake::default().with("https://dl/app", package.to_vec()),
            &Signer::new(1),
            "1.1.0",
            &format!("{}  other-file\n", sha(package)),
        );
        assert!(matches!(
            apply(&fake, &offer(package), &target, &mut |_| ()),
            Err(UpdateError::Release(_))
        ));
        assert_eq!(
            *fake.requested.lock().unwrap(),
            ["https://dl/sums", "https://dl/sums.sig"]
        );
        assert_eq!(contents(&dir), "old image");
    }

    #[test]
    fn an_untrusted_release_is_refused_before_anything_is_downloaded() {
        let package = b"evil image bytes";
        let name = offer(package).asset.name;
        let sums = format!("{}  {name}\n", sha(package));
        let genuine = Signer::new(1).sign("1.1.0".parse().unwrap(), b"another list");
        let releases = [
            // The publisher's account is taken over: valid checksums, signed by someone else.
            serve(Fake::default(), &Signer::new(9), "1.1.0", &sums),
            // An old, genuinely signed release offered as the new version.
            serve(Fake::default(), &Signer::new(1), "1.0.0", &sums),
            // The checksum list was changed after signing.
            Fake::default()
                .with("https://dl/sums", sums.clone())
                .with("https://dl/sums.sig", genuine),
            // No signature at all.
            Fake::default().with("https://dl/sums", sums.clone()),
        ];
        for fake in releases {
            let (dir, target, _) = setup(package, package, &sha(package));
            let fake = fake.with("https://dl/app", package.to_vec());
            assert!(apply(&fake, &offer(package), &target, &mut |_| ()).is_err());
            let requested = fake.requested.lock().unwrap().clone();
            assert!(!requested.contains(&"https://dl/app".to_owned()));
            assert_eq!(contents(&dir), "old image");
        }
    }

    #[test]
    fn check_reads_the_latest_release_url_only() {
        let json = r#"{"tag_name":"v1.1.0","assets":[{"name":"Reframe-linux-x86_64.AppImage","size":5},{"name":"SHA256SUMS.txt","size":5},{"name":"SHA256SUMS.txt.sig","size":128}]}"#;
        let fake = Fake::default().with(LATEST_RELEASE_URL, json);
        let current: Version = "1.0.0".parse().unwrap();
        let found = check(&fake, current, Platform::LinuxX64).unwrap().unwrap();
        assert_eq!(found.version.to_string(), "1.1.0");
        assert_eq!(*fake.requested.lock().unwrap(), [LATEST_RELEASE_URL]);
        let same: Version = "1.1.0".parse().unwrap();
        assert_eq!(check(&fake, same, Platform::LinuxX64).unwrap(), None);
    }
}
