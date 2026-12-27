//! `cargo xtask`: build tooling. `ffmpeg` builds or verifies the pinned LGPL FFmpeg,
//! `setup` and `run` get a newcomer to a running app, `starter-assets` regenerates the packs under `assets/packs/`, `licenses` and `release-key` serve
//! releases, `bench` measures speed, `schema` writes the JSON Schema of the project file and `skills` loads newer
//! versions of the skills that others wrote.

pub mod bench;
pub mod build;
pub mod error;
pub mod fetch;
pub mod licenses;
pub mod manifest;
pub mod platform;
pub mod prebuilt;
pub mod release_key;
pub mod setup;
pub mod skills;
pub mod starter;
pub mod translations;
pub mod verify;

use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};

use crate::build::{BuildOptions, Layout};
use crate::error::XtaskError;

#[derive(Debug, Parser)]
#[command(name = "xtask", about = "Reframe build tooling")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Find text in the interface that cannot be translated.
    Translations {
        /// Put `qsTr` around everything that stands alone. Text joined with `+` is only listed: it
        /// needs one sentence with %1 in place of the pieces.
        #[arg(long)]
        wrap: bool,
    },
    /// Load the newest texts of the skills that others wrote (crates/skills/community/sources.toml) and pack them for
    /// the app. Read what changed before you commit it: the agent will do what it says.
    Skills {
        /// Load nothing; only pack the folder again after a change by hand.
        #[arg(long)]
        offline: bool,
    },
    /// Say what is missing on this computer to work on reframe, and how to get it.
    Setup {
        /// How much you want to work on; each level includes the ones before it.
        #[arg(long, value_enum, default_value = "app")]
        level: setup::Level,
    },
    /// Build and start the app.
    Run {
        #[arg(long)]
        release: bool,
        /// Passed on to the app, for example a project folder.
        #[arg(last = true)]
        arguments: Vec<String>,
    },
    /// Put the pinned LGPL FFmpeg into vendor/ffmpeg/<target>/: a ready-made build where there is one,
    /// else compiled. Or verify an existing build.
    Ffmpeg {
        /// Only check that the installed build is LGPL-clean (no GPL, no non-free); no build.
        #[arg(long)]
        verify: bool,
        /// Print the FFmpeg configure switches for the target and exit.
        #[arg(long)]
        print_configure: bool,
        /// Target triple (default: the host).
        #[arg(long)]
        target: Option<String>,
        /// Parallel jobs (default: CARGO_BUILD_JOBS or 3).
        #[arg(long)]
        jobs: Option<usize>,
        /// Compile even when the stamp matches.
        #[arg(long)]
        force: bool,
        /// Compile instead of downloading a ready-made build.
        #[arg(long)]
        build: bool,
        /// Pack the finished build into this .tar.gz and print its entry for
        /// vendor/ffmpeg-prebuilt.toml (used by .github/workflows/ffmpeg.yml).
        #[arg(long)]
        package: Option<PathBuf>,
    },
    /// Regenerate the bundled starter-asset packs (LUTs, sounds, stickers) in
    /// assets/packs/, byte-identical to the committed files.
    StarterAssets {
        /// Output directory (default: the repository's assets/packs).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Write the licences/ folder that every package carries, or check a finished package.
    Licenses {
        /// Target triple of the package (default: the host).
        #[arg(long)]
        target: Option<String>,
        /// The Qt version inside the package, for example 6.8.3.
        #[arg(long, required_unless_present = "check")]
        qt_version: Option<String>,
        /// The folder to write; replaced when it exists.
        #[arg(long, required_unless_present = "check")]
        out: Option<PathBuf>,
        /// Check that every shared library in this package folder is explained by a text.
        #[arg(long, conflicts_with_all = ["target", "qt_version", "out"])]
        check: Option<PathBuf>,
    },
    /// The Ed25519 key that updates are signed with (docs/wiki/store-release.md). Owner only.
    #[command(subcommand)]
    ReleaseKey(ReleaseKeyCommand),
    /// Run the render and app benchmark examples in release mode and print a Markdown report.
    Bench {
        /// Run only this case (the name in the report's Case column).
        #[arg(long)]
        case: Option<String>,
        /// Scale every case down for a fast, lower-precision run.
        #[arg(long)]
        quick: bool,
        /// Also write the raw report (samples, statistics, environment) as JSON to this path.
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Write the JSON Schema of the project file, generated from the types that read it.
    Schema,
}

#[derive(Debug, Subcommand)]
pub enum ReleaseKeyCommand {
    /// Create a private key file outside the repository and print its public line for
    /// crates/update/keys/release.txt.
    New {
        /// `current` or `spare`.
        name: String,
        /// Where to write the private key; the file must not exist.
        #[arg(long)]
        out: PathBuf,
    },
    /// Sign a release's SHA256SUMS.txt; writes SHA256SUMS.txt.sig beside it.
    Sign {
        #[arg(long)]
        key: PathBuf,
        /// The release version, for example 1.2.0.
        version: String,
        checksums: PathBuf,
    },
    /// Fail unless the app is built with two different public keys.
    Check,
}

/// The published schema, from the repository's root.
pub const SCHEMA_PATH: &str = "docs/schema/project-v8.schema.json";

/// The schema as it is published.
pub fn schema_text() -> String {
    format!("{:#}\n", reframe_core::schema::project_schema())
}

pub fn repo_root() -> PathBuf {
    let raw = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    raw.canonicalize()
        .map(|path| without_verbatim_prefix(&path))
        .unwrap_or(raw)
}

/// Windows canonicalizes to `\\?\D:\...`, which MSYS2 tools and `tar` cannot read.
fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

pub fn default_jobs(env_value: Option<&str>) -> usize {
    env_value
        .and_then(|v| v.parse().ok())
        .filter(|j| *j > 0)
        .unwrap_or(3)
}

pub fn run(cli: Cli) -> Result<(), XtaskError> {
    let root = repo_root();
    match cli.command {
        Command::Ffmpeg {
            verify,
            print_configure,
            target,
            jobs,
            force,
            build,
            package,
        } => match package {
            Some(out) => {
                let target = target.map_or_else(build::host_triple, Ok)?;
                let prefix = Layout::new(&root, &target).prefix;
                print!("{}", prebuilt::package(&target, &prefix, &out)?);
                Ok(())
            }
            None => ffmpeg(root, verify, print_configure, target, jobs, (force, build)),
        },
        Command::Translations { wrap } => translations::run(&root, wrap),
        Command::Setup { level } => setup::check(&root, level),
        Command::Run { release, arguments } => setup::run_app(&root, release, &arguments),
        Command::StarterAssets { out } => {
            let out = out.unwrap_or_else(|| root.join("assets").join("packs"));
            starter::generate(&out)?;
            println!("starter packs written to {}", out.display());
            Ok(())
        }
        Command::Licenses {
            target,
            qt_version,
            out,
            check,
        } => match (check, qt_version, out) {
            (Some(package), _, _) => {
                let count = licenses::check(&package)?;
                println!("licences: all {count} shared libraries are explained");
                Ok(())
            }
            (None, Some(qt_version), Some(out)) => {
                let target = target.map_or_else(build::host_triple, Ok)?;
                let count = licenses::collect(&root, &target, &qt_version, &out)?;
                println!(
                    "licences of {count} components written to {}",
                    out.display()
                );
                Ok(())
            }
            _ => Err(XtaskError::Licences(
                "--qt-version and --out are needed".to_owned(),
            )),
        },
        Command::ReleaseKey(command) => release_key(&root, command),
        Command::Bench { case, quick, json } => {
            bench::run(&root, case.as_deref(), quick, json.as_deref())
        }
        Command::Skills { offline } => skills::run(&root, offline),
        Command::Schema => {
            let path = root.join(SCHEMA_PATH);
            let io = |source| XtaskError::Io {
                path: path.clone(),
                source,
            };
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder).map_err(io)?;
            }
            std::fs::write(&path, schema_text()).map_err(io)?;
            println!("schema written to {}", path.display());
            Ok(())
        }
    }
}

fn release_key(root: &Path, command: ReleaseKeyCommand) -> Result<(), XtaskError> {
    match command {
        ReleaseKeyCommand::New { name, out } => {
            let public = release_key::create(&out, root)?;
            println!("{}", release_key::list_entry(&name, public));
        }
        ReleaseKeyCommand::Sign {
            key,
            version,
            checksums,
        } => {
            let version = version
                .parse()
                .map_err(|e: reframe_update::UpdateError| XtaskError::ReleaseKey(e.to_string()))?;
            let trusted = release_key::check_list()?;
            let out = release_key::sign(&key, version, &checksums, &trusted)?;
            println!("wrote {}", out.display());
        }
        ReleaseKeyCommand::Check => {
            println!("{} release keys", release_key::check_list()?.len());
        }
    }
    Ok(())
}

fn ffmpeg(
    root: PathBuf,
    verify: bool,
    print_configure: bool,
    target: Option<String>,
    jobs: Option<usize>,
    (force, compile): (bool, bool),
) -> Result<(), XtaskError> {
    let target = match target {
        Some(t) => t,
        None => build::host_triple()?,
    };
    let manifest_path = root.join("vendor").join("ffmpeg.toml");
    let manifest_text =
        std::fs::read_to_string(&manifest_path).map_err(|source| XtaskError::Io {
            path: manifest_path,
            source,
        })?;
    let layout = Layout::new(&root, &target);
    if print_configure {
        let manifest = manifest::Manifest::parse(&manifest_text)?;
        for arg in build::ffmpeg_configure_args(&manifest, &target, &layout.prefix, None)? {
            println!("{arg}");
        }
        return Ok(());
    }
    if verify {
        let checked = verify::verify_prefix(&layout.prefix)?;
        println!("LGPL-only: verified {}", checked.join(", "));
        return Ok(());
    }
    let jobs =
        jobs.unwrap_or_else(|| default_jobs(std::env::var("CARGO_BUILD_JOBS").ok().as_deref()));
    build::build(
        &manifest_text,
        &BuildOptions {
            repo_root: root,
            target,
            jobs,
            force,
            compile,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_verbatim_prefix_is_dropped_only_before_a_drive() {
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\D:\a\reframe")),
            Path::new(r"D:\a\reframe")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\UNC\host\share")),
            Path::new(r"\\?\UNC\host\share")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new("/r/reframe")),
            Path::new("/r/reframe")
        );
    }

    #[test]
    fn jobs_default_and_parse() {
        assert_eq!(default_jobs(None), 3);
        assert_eq!(default_jobs(Some("8")), 8);
        assert_eq!(default_jobs(Some("0")), 3);
        assert_eq!(default_jobs(Some("x")), 3);
    }

    #[test]
    fn cli_parses_flags() {
        let cli = Cli::try_parse_from([
            "xtask", "ffmpeg", "--verify", "--jobs", "2", "--target", "t",
        ])
        .unwrap();
        let Command::Ffmpeg {
            verify,
            jobs,
            target,
            force,
            print_configure,
            ..
        } = cli.command
        else {
            panic!("expected the ffmpeg command");
        };
        assert!(verify && !force && !print_configure);
        assert_eq!(jobs, Some(2));
        assert_eq!(target.as_deref(), Some("t"));
        assert!(Cli::try_parse_from(["xtask", "nope"]).is_err());
    }

    #[test]
    fn starter_assets_defaults_to_the_repo_packs_folder() {
        let cli =
            Cli::try_parse_from(["xtask", "starter-assets"]).unwrap_or_else(|e| panic!("{e}"));
        let Command::StarterAssets { out } = cli.command else {
            panic!("expected the starter-assets command");
        };
        assert!(
            out.is_none(),
            "the default is the repository's assets/packs"
        );
        assert!(Cli::try_parse_from(["xtask", "starter-assets", "--out", "/tmp/p"]).is_ok());
    }

    #[test]
    fn print_configure_runs_for_known_target() {
        let cli = Cli::try_parse_from([
            "xtask",
            "ffmpeg",
            "--print-configure",
            "--target",
            "aarch64-linux-android",
        ])
        .unwrap();
        run(cli).unwrap();
        let cli = Cli::try_parse_from([
            "xtask",
            "ffmpeg",
            "--print-configure",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .unwrap();
        assert!(run(cli).is_err());
    }

    #[test]
    fn verify_of_a_missing_build_is_an_error() {
        let cli = Cli::try_parse_from([
            "xtask",
            "ffmpeg",
            "--verify",
            "--target",
            "x86_64-pc-windows-msvc",
        ])
        .unwrap();
        assert!(matches!(run(cli), Err(XtaskError::NotBuilt(_))));
    }
}
