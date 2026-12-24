//! `setup` says what is missing on this computer and how to get it; `run` starts the app.

use std::path::{Path, PathBuf};
use std::process::Command;

use clap::ValueEnum;

use crate::build::{self, Layout};
use crate::error::XtaskError;

/// The one Qt version, for every platform, script and workflow.
pub const QT_VERSION: &str = ".qt-version";

/// How much of the project somebody wants to work on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Level {
    /// Project format, effects, sound, agent: Rust is enough.
    Core,
    /// Reading, drawing and writing video.
    Video,
    /// The app itself.
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum System {
    MacOs,
    Linux,
    Windows,
}

const HERE: System = if cfg!(target_os = "macos") {
    System::MacOs
} else if cfg!(windows) {
    System::Windows
} else {
    System::Linux
};

struct Finding {
    level: Level,
    what: String,
    /// What to do about it, when it is missing.
    missing: Option<String>,
}

fn answers(program: &str, argument: &str) -> bool {
    let output = Command::new(program).arg(argument).output();
    output.is_ok_and(|output| output.status.success())
}

/// How to install a tool. `names` are its packages for Homebrew, apt and winget.
fn install(system: System, [brew, apt, winget]: [&str; 3]) -> String {
    match system {
        System::MacOs if brew == "xcode" => "xcode-select --install".to_owned(),
        System::MacOs => format!("brew install {brew}"),
        System::Linux => format!("sudo apt-get install {apt}"),
        System::Windows => format!("winget install {winget}"),
    }
}

pub fn qt_version(root: &Path) -> Result<String, XtaskError> {
    let path = root.join(QT_VERSION);
    let text = std::fs::read_to_string(&path).map_err(|source| XtaskError::Io { path, source })?;
    Ok(text.trim().to_owned())
}

/// Where a `qmake` can be, best first: the one asked for, the kit of the project's version, then
/// whatever the system has.
fn qmakes(version: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    found.extend(std::env::var_os("QMAKE").map(PathBuf::from));
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let qt = std::env::var_os("REFRAME_QT_ROOT")
        .map(PathBuf::from)
        .or_else(|| home.map(|home| PathBuf::from(home).join("Qt")));
    if let Some(qt) = qt {
        let kit = match HERE {
            System::MacOs => "macos",
            System::Linux => "gcc_64",
            System::Windows => "msvc2022_64",
        };
        let name = if HERE == System::Windows {
            "qmake.exe"
        } else {
            "qmake"
        };
        found.push(qt.join(version).join(kit).join("bin").join(name));
    }
    found.extend(
        [
            "/opt/homebrew/bin/qmake",
            "/usr/local/bin/qmake",
            "qmake6",
            "qmake",
        ]
        .map(PathBuf::from),
    );
    found
}

/// The first `qmake` of Qt 6, and its version.
fn qmake(version: &str) -> Option<(PathBuf, String)> {
    qmakes(version).into_iter().find_map(|path| {
        let output = Command::new(&path)
            .args(["-query", "QT_VERSION"])
            .output()
            .ok()?;
        let found = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (output.status.success() && found.starts_with("6.")).then_some((path, found))
    })
}

fn findings(root: &Path, level: Level) -> Result<Vec<Finding>, XtaskError> {
    let target = build::host_triple()?;
    let tool = |level, what: &str, there: bool, packages| Finding {
        level,
        what: what.to_owned(),
        missing: (!there).then(|| install(HERE, packages)),
    };
    let mut list = vec![Finding {
        level: Level::Core,
        what: format!("Rust for {target}"),
        missing: None,
    }];
    let compiler = HERE == System::Windows || answers("cc", "--version");
    let vs = "Microsoft.VisualStudio.2022.BuildTools";
    list.push(tool(
        Level::Core,
        "C compiler",
        compiler,
        ["xcode", "build-essential", vs],
    ));
    list.push(tool(
        Level::Core,
        "cmake",
        answers("cmake", "--version"),
        ["cmake", "cmake", "Kitware.CMake"],
    ));
    let hook = root.join(".githooks/pre-commit").exists()
        && Command::new("git")
            .current_dir(root)
            .args(["config", "core.hooksPath"])
            .output()
            .is_ok_and(|output| output.stdout.starts_with(b".githooks"));
    list.push(Finding {
        level: Level::Core,
        what: "checks before every commit".to_owned(),
        missing: (!hook).then(|| "scripts/install-hooks.sh".to_owned()),
    });
    if level >= Level::Video {
        if HERE != System::Windows {
            let there = answers("pkg-config", "--version");
            list.push(tool(
                Level::Video,
                "pkg-config",
                there,
                ["pkgconf", "pkg-config", ""],
            ));
        }
        let clang = answers("clang", "--version") || std::env::var_os("LIBCLANG_PATH").is_some();
        list.push(tool(
            Level::Video,
            "libclang",
            clang,
            ["xcode", "libclang-dev", "LLVM.LLVM"],
        ));
        let built = Layout::new(root, &target)
            .prefix
            .join(crate::prebuilt::STAMP)
            .exists();
        list.push(Finding {
            level: Level::Video,
            what: "FFmpeg, our own build".to_owned(),
            missing: (!built).then(|| "cargo xtask ffmpeg".to_owned()),
        });
    }
    if level >= Level::App {
        let version = qt_version(root)?;
        let (what, missing) = match qmake(&version) {
            Some((path, found)) if found == version => {
                (format!("Qt {found} at {}", path.display()), None)
            }
            Some((path, found)) => (
                format!(
                    "Qt {found} at {} (releases are built with {version})",
                    path.display()
                ),
                None,
            ),
            None if HERE == System::Windows => (
                format!("Qt {version}"),
                Some(format!(
                    "pip install aqtinstall && aqt install-qt windows desktop {version} win64_msvc2022_64 -O %USERPROFILE%\\Qt"
                )),
            ),
            None => (
                format!("Qt {version}"),
                Some("scripts/install-qt.sh desktop".to_owned()),
            ),
        };
        list.push(Finding {
            level: Level::App,
            what,
            missing,
        });
    }
    Ok(list)
}

/// Prints what is there and what is missing for `level`; fails when something is missing.
pub fn check(root: &Path, level: Level) -> Result<(), XtaskError> {
    let list = findings(root, level)?;
    let missing = list
        .iter()
        .filter(|finding| finding.missing.is_some())
        .count();
    for Finding {
        level,
        what,
        missing,
    } in list
    {
        let level = format!("{level:?}").to_lowercase();
        match missing {
            None => println!("ok       {level:<6}{what}"),
            Some(help) => println!("missing  {level:<6}{what}\n               {help}"),
        }
    }
    if missing == 0 {
        println!(
            "\nReady. {}",
            match level {
                Level::Core => "Try: cargo test",
                Level::Video => "Try: cargo test -p reframe-render",
                Level::App => "Try: cargo xtask run",
            }
        );
        return Ok(());
    }
    Err(XtaskError::Setup(missing))
}

/// Builds and starts the app with the Qt that `setup` finds.
pub fn run_app(root: &Path, release: bool, arguments: &[String]) -> Result<(), XtaskError> {
    let version = qt_version(root)?;
    let (qmake, _) = qmake(&version).ok_or(XtaskError::Setup(1))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.current_dir(root).env("QMAKE", &qmake);
    command.args(["run", "-p", "reframe-app"]);
    if release {
        command.arg("--release");
    }
    let target = build::host_triple()?;
    let ffmpeg = Layout::new(root, &target).prefix;
    if HERE == System::Linux {
        // Linux binaries do not record where the pinned libraries are.
        let mut paths = vec![ffmpeg.join("lib")];
        paths.extend(
            std::env::var_os("LD_LIBRARY_PATH")
                .iter()
                .flat_map(std::env::split_paths),
        );
        if let Ok(joined) = std::env::join_paths(paths) {
            command.env("LD_LIBRARY_PATH", joined);
        }
    }
    build::run(command.arg("--").args(arguments))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_gets_its_own_command() {
        let cmake = ["cmake", "cmake", "Kitware.CMake"];
        assert_eq!(install(System::MacOs, cmake), "brew install cmake");
        assert_eq!(install(System::Linux, cmake), "sudo apt-get install cmake");
        assert_eq!(
            install(System::Windows, cmake),
            "winget install Kitware.CMake"
        );
        let compiler = ["xcode", "build-essential", "x"];
        assert_eq!(install(System::MacOs, compiler), "xcode-select --install");
    }

    #[test]
    fn a_level_includes_those_below() {
        let root = crate::repo_root();
        let count = |level| findings(&root, level).unwrap().len();
        assert!(count(Level::Core) < count(Level::Video));
        assert!(count(Level::Video) < count(Level::App));
    }

    /// Changing the Qt version means changing one line.
    #[test]
    fn the_qt_version_is_written_once() {
        let root = crate::repo_root();
        let version = qt_version(&root).unwrap();
        assert_eq!(version.split('.').count(), 3, "{version}");
        for folder in ["scripts", ".github/workflows", "crates/app", ".cargo"] {
            for entry in std::fs::read_dir(root.join(folder)).unwrap() {
                let path = entry.unwrap().path();
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let code = text
                    .lines()
                    .filter(|line| !line.trim_start().starts_with('#'));
                for line in code {
                    assert!(!line.contains(&version), "{}: {line}", path.display());
                }
            }
        }
    }

    /// The architecture page lists the crates there are.
    #[test]
    fn the_architecture_page_names_every_crate() {
        let root = crate::repo_root();
        let page = std::fs::read_to_string(root.join("docs/wiki/architecture.md")).unwrap();
        for entry in std::fs::read_dir(root.join("crates")).unwrap() {
            let entry = entry.unwrap();
            if entry.path().join("Cargo.toml").exists() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let named = page
                    .lines()
                    .any(|line| line.starts_with('|') && line.contains(&format!("`{name}`")));
                assert!(named, "docs/wiki/architecture.md has no row for `{name}`");
            }
        }
    }
}
