//! Self-update for the Windows and Linux builds, which ship as GitHub Releases. macOS, iOS and
//! Android ship through their stores and update there: on those platforms [`Platform::current`] is
//! `None` and nothing in this crate runs.
//!
//! The flow ([`check`], then [`apply`]): ask the GitHub API for the latest release, build the
//! package and `SHA256SUMS.txt` URLs from the pinned repository and the validated tag, check that a trusted key
//! signed the checksum file for exactly this version ([`signature`]), download the package with a
//! size cap, verify its SHA-256 against that file, and replace the installation ([`Target`]). Everything network-facing sits behind [`Fetch`]; the real transport
//! ([`Http`], feature `http`) is HTTPS with the operating system's trust store. Nothing runs
//! unless the user turned update checks on or asked for one ([`Prefs`]).
//!
//! [`Controller`] is the Qt-free state machine the editor shell publishes to QML.

mod apply;
mod controller;
mod error;
mod fetch;
mod install;
mod prefs;
mod release;
pub mod signature;
mod version;

pub use apply::{apply, check};
pub use controller::{Controller, Phase};
pub use error::{Result, UpdateError};
pub use fetch::Fetch;
#[cfg(feature = "http")]
pub use fetch::Http;
pub use install::{OLD_SUFFIX, PACKAGE_MARKER, Target};
pub use prefs::{CHECK_INTERVAL_SECS, PREFS_FILE, Prefs};
pub use release::{Asset, LATEST_RELEASE_URL, Offer, Platform};
pub use version::Version;
