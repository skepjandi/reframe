use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum XtaskError {
    #[error("manifest: {0}")]
    Manifest(String),
    #[error("cannot read or write {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("checksum mismatch for {name}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        name: String,
        expected: String,
        actual: String,
    },
    #[error("starter packs: {0}")]
    Starter(String),
    #[error("licences: {0}")]
    Licences(String),
    #[error("release key: {0}")]
    ReleaseKey(String),
    #[error("`{command}` failed ({status})")]
    CommandFailed { command: String, status: String },
    #[error("cannot start `{command}`: {source}")]
    CommandStart {
        command: String,
        source: std::io::Error,
    },
    #[error("unsupported target {0}")]
    UnsupportedTarget(String),
    #[error(
        "target {0} cannot be built here: only the host and the iOS targets in platform::CROSS_TARGETS have a toolchain (use --print-configure for other targets' flags)"
    )]
    CrossBuild(String),
    #[error("no FFmpeg build at {0}; run `cargo xtask ffmpeg`")]
    NotBuilt(PathBuf),
    #[error("FFmpeg build is not LGPL-clean: {}", .0.join("; "))]
    NotLgpl(Vec<String>),
    #[error("cannot determine the host target from `rustc -vV`")]
    UnknownHost,
    #[error("{0} texts cannot be translated; see `cargo xtask translations --help`")]
    Untranslated(usize),
    #[error(
        "{0} is a link to the FFmpeg of another checkout, and that build does not fit this one; replacing it would break the others. Run `cargo xtask ffmpeg` in the checkout that owns it, or add --force"
    )]
    SharedBuild(PathBuf),
    #[error("ready-made FFmpeg: {0}")]
    Prebuilt(String),
    #[error("{0} missing; the commands above install what this project needs")]
    Setup(usize),
    #[error("bench: {0}")]
    Bench(String),
    #[error("skills: {0}")]
    Skills(String),
}
