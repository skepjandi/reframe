//! Typed errors for the updater. Nothing in this crate panics on hostile input: release JSON,
//! checksum files and zip packages all come off the network.

/// Everything that can go wrong while checking for, downloading or installing an update.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// This build is not distributed on GitHub Releases or is not an updatable install.
    #[error("this installation does not update itself: {0}")]
    Unsupported(&'static str),
    /// The release server could not be reached or answered with an error.
    #[error("could not reach the release server: {0}")]
    Network(String),
    /// The release data is missing something the updater needs.
    #[error("the release is not usable: {0}")]
    Release(String),
    /// The downloaded file is not the file the release checksums describe.
    #[error("the download does not match the published checksum")]
    ChecksumMismatch,
    /// The release is not signed by a key compiled into this app.
    #[error("the update is not trusted: {0}")]
    Signature(&'static str),
    /// A response or package is larger than the updater accepts.
    #[error("{what} is larger than the {limit} byte limit")]
    TooLarge { what: &'static str, limit: u64 },
    /// The package is not a valid Reframe desktop package.
    #[error("the update package is not valid: {0}")]
    Package(String),
    /// Filesystem failure.
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl UpdateError {
    pub(crate) fn io(context: impl Into<String>, source: std::io::Error) -> UpdateError {
        UpdateError::Io {
            context: context.into(),
            source,
        }
    }
}

/// Crate result alias.
pub type Result<T> = std::result::Result<T, UpdateError>;
