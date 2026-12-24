//! Who may publish an update. `SHA256SUMS.txt` is signed with an Ed25519 key that never touches
//! GitHub, so someone who can publish a release still cannot make an installed app accept it.
//!
//! The signature covers the version as well as the checksums: an old, genuinely signed release
//! offered again under a new tag does not verify.

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};

use crate::error::{Result, UpdateError};
use crate::version::Version;

/// The keys compiled into this build (`keys/release.txt`).
const TRUSTED: &str = include_str!("../keys/release.txt");
/// Keeps a release signature from being valid for anything else the key might ever sign.
const DOMAIN: &str = "reframe update v1";

/// An Ed25519 public key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicKey(pub [u8; 32]);

/// Exactly the bytes that are signed for a release.
pub fn signed_message(version: Version, checksums: &[u8]) -> Vec<u8> {
    let mut message = format!("{DOMAIN}\n{version}\n").into_bytes();
    message.extend_from_slice(checksums);
    message
}

/// The keys this build trusts.
///
/// # Errors
/// [`UpdateError::Signature`] when the compiled-in list is malformed or empty.
pub fn trusted_keys() -> Result<Vec<PublicKey>> {
    parse_keys(TRUSTED)
}

/// Parses `<name> <64 hex digits>` lines; `#` starts a comment.
///
/// # Errors
/// [`UpdateError::Signature`] for a malformed line or a list without a key.
pub fn parse_keys(text: &str) -> Result<Vec<PublicKey>> {
    let keys = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            line.split_once(char::is_whitespace)
                .and_then(|(_, hex)| decode_hex(hex.trim()))
                .map(PublicKey)
                .ok_or(UpdateError::Signature("a release key is malformed"))
        })
        .collect::<Result<Vec<_>>>()?;
    if keys.is_empty() {
        return Err(UpdateError::Signature("this build has no release key"));
    }
    Ok(keys)
}

/// Checks that `signature` (128 hex digits) is one of `keys`' signature over `checksums` as the
/// checksum file of `version`.
///
/// # Errors
/// [`UpdateError::Signature`] in every other case.
pub fn verify(
    version: Version,
    checksums: &[u8],
    signature: &[u8],
    keys: &[PublicKey],
) -> Result<()> {
    let signature: [u8; 64] = std::str::from_utf8(signature)
        .ok()
        .and_then(|text| decode_hex(text.trim()))
        .ok_or(UpdateError::Signature("the signature is malformed"))?;
    let message = signed_message(version, checksums);
    let valid = keys.iter().any(|key| {
        UnparsedPublicKey::new(&ED25519, key.0)
            .verify(&message, &signature)
            .is_ok()
    });
    if valid {
        Ok(())
    } else {
        Err(UpdateError::Signature(
            "the release is not signed by a key this app trusts",
        ))
    }
}

fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
pub(crate) mod testing {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};

    use super::{PublicKey, signed_message};
    use crate::version::Version;

    /// A signer derived from `seed`; only for tests.
    pub struct Signer(Ed25519KeyPair);

    impl Signer {
        pub fn new(seed: u8) -> Signer {
            Signer(Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap())
        }

        pub fn public(&self) -> PublicKey {
            PublicKey(self.0.public_key().as_ref().try_into().unwrap())
        }

        pub fn sign(&self, version: Version, checksums: &[u8]) -> String {
            self.0
                .sign(&signed_message(version, checksums))
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Signer;
    use super::*;

    const SUMS: &[u8] = b"00ff  Reframe-linux-x86_64.AppImage\n";

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn either_trusted_key_is_enough() {
        let (current, spare) = (Signer::new(1), Signer::new(2));
        let keys = [current.public(), spare.public()];
        for signer in [&current, &spare] {
            let signature = signer.sign(version("1.2.0"), SUMS);
            assert!(verify(version("1.2.0"), SUMS, signature.as_bytes(), &keys).is_ok());
            let with_newline = format!("{signature}\n");
            assert!(verify(version("1.2.0"), SUMS, with_newline.as_bytes(), &keys).is_ok());
        }
    }

    #[test]
    fn a_stranger_a_changed_list_and_another_version_are_refused() {
        let signer = Signer::new(1);
        let keys = [signer.public()];
        let signature = signer.sign(version("1.2.0"), SUMS);
        let stranger = Signer::new(9).sign(version("1.2.0"), SUMS);
        let refused = |v: &str, sums: &[u8], s: &str| {
            matches!(
                verify(version(v), sums, s.as_bytes(), &keys),
                Err(UpdateError::Signature(_))
            )
        };
        assert!(refused("1.2.0", SUMS, &stranger));
        assert!(refused(
            "1.2.0",
            b"00fe  Reframe-linux-x86_64.AppImage\n",
            &signature
        ));
        assert!(refused("1.3.0", SUMS, &signature));
        assert!(refused("1.2.0", SUMS, ""));
        assert!(refused("1.2.0", SUMS, &signature[..126]));
        assert!(refused("1.2.0", SUMS, &"zz".repeat(64)));
        assert!(refused("1.2.0", SUMS, &"é".repeat(64)));
    }

    #[test]
    fn key_lists_are_strict_and_never_empty() {
        let hex = "ab".repeat(32);
        let keys = parse_keys(&format!("# note\n\ncurrent {hex}\nspare  {hex}\n")).unwrap();
        assert_eq!(keys, [PublicKey([0xab; 32]); 2]);
        for bad in ["", "# only a note", "current", "current abcd", &hex] {
            assert!(parse_keys(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_compiled_in_list_has_no_malformed_line() {
        assert!(!matches!(
            trusted_keys(),
            Err(UpdateError::Signature("a release key is malformed"))
        ));
    }
}
