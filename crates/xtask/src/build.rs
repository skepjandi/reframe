//! Builds the pinned codec libraries and FFmpeg into `vendor/ffmpeg/<target>/`.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::XtaskError;
use crate::fetch;
use crate::manifest::{BuildKind, Lib, Manifest};
use crate::platform;

pub struct BuildOptions {
    pub repo_root: PathBuf,
    pub target: String,
    pub jobs: usize,
    pub force: bool,
}

pub struct Layout {
    pub prefix: PathBuf,
    pub work: PathBuf,
    pub downloads: PathBuf,
}

impl Layout {
    pub fn new(repo_root: &Path, target: &str) -> Layout {
        Layout {
            prefix: repo_root.join("vendor").join("ffmpeg").join(target),
            work: repo_root.join(".cache").join("ffmpeg-build").join(target),
            downloads: repo_root.join(".cache").join("downloads"),
        }
    }
}

pub fn run(command: &mut Command) -> Result<(), XtaskError> {
    let text = format!("{command:?}");
    let status = command
        .status()
        .map_err(|source| XtaskError::CommandStart {
            command: text.clone(),
            source,
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(XtaskError::CommandFailed {
            command: text,
            status: status.to_string(),
        })
    }
}

/// The Rust host triple, read from `rustc -vV`.
pub fn host_triple() -> Result<String, XtaskError> {
    let out = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|source| XtaskError::CommandStart {
            command: "rustc -vV".to_owned(),
            source,
        })?;
    parse_host(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_host(rustc_vv: &str) -> Result<String, XtaskError> {
    rustc_vv
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .ok_or(XtaskError::UnknownHost)
}

/// The complete `./configure` argument list for FFmpeg.
pub fn ffmpeg_configure_args(
    manifest: &Manifest,
    target: &str,
    prefix: &Path,
) -> Result<Vec<String>, XtaskError> {
    let mut args = vec![format!("--prefix={}", prefix.display())];
    args.extend(platform::COMMON.iter().map(|s| (*s).to_owned()));
    args.extend(platform::platform_flags(target)?);
    args.extend(manifest.lib.iter().map(|l| l.ffmpeg_flag.clone()));
    args.push(format!(
        "--extra-cflags=-I{}",
        prefix.join("include").display()
    ));
    args.push(format!(
        "--extra-ldflags=-L{}",
        prefix.join("lib").display()
    ));
    Ok(args)
}

/// Identifies a build by the manifest and the configure switches; the install location is not
/// part of it, so moving the checkout does not force a rebuild.
fn stamp(manifest_text: &str, args: &[String], prefix: &Path) -> Result<String, XtaskError> {
    let mut input = manifest_text.as_bytes().to_vec();
    let prefix = prefix.to_string_lossy();
    for arg in args {
        input.extend(arg.replace(prefix.as_ref(), "<prefix>").as_bytes());
        input.push(b'\n');
    }
    fetch::sha256_hex(&input[..]).map_err(|source| XtaskError::Io {
        path: PathBuf::from("<stamp>"),
        source,
    })
}

fn extract(archive: &Path, into: &Path) -> Result<(), XtaskError> {
    std::fs::create_dir_all(into).map_err(|source| XtaskError::Io {
        path: into.to_path_buf(),
        source,
    })?;
    run(Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(into))
}

fn build_lib(
    lib: &Lib,
    src: &Path,
    prefix: &Path,
    jobs: usize,
    pkg_path: &str,
) -> Result<(), XtaskError> {
    let jobs = jobs.to_string();
    let with_env = |c: &mut Command| {
        c.env("PKG_CONFIG_PATH", pkg_path);
    };
    match lib.build {
        BuildKind::Autotools => {
            let mut configure = Command::new("./configure");
            configure
                .current_dir(src)
                .arg(format!("--prefix={}", prefix.display()))
                .args(&lib.args);
            with_env(&mut configure);
            run(&mut configure)?;
            run(Command::new("make").current_dir(src).args(["-j", &jobs]))?;
            run(Command::new("make").current_dir(src).arg("install"))
        }
        BuildKind::Cmake => {
            let build = src.join("reframe-build");
            let mut configure = Command::new("cmake");
            configure
                .arg("-S")
                .arg(src)
                .arg("-B")
                .arg(&build)
                .arg(format!("-DCMAKE_INSTALL_PREFIX={}", prefix.display()))
                .arg("-DCMAKE_INSTALL_LIBDIR=lib")
                .arg("-DCMAKE_BUILD_TYPE=Release")
                .args(&lib.args);
            with_env(&mut configure);
            run(&mut configure)?;
            run(Command::new("cmake")
                .arg("--build")
                .arg(&build)
                .args(["--parallel", &jobs]))?;
            run(Command::new("cmake").arg("--install").arg(&build))
        }
        BuildKind::Make => {
            let mut make = Command::new("make");
            make.current_dir(src)
                .args(["-j", &jobs])
                .arg(format!("PREFIX={}", prefix.display()))
                .args(&lib.args);
            with_env(&mut make);
            run(&mut make)
        }
    }
}

/// Keeps pkg-config's package names canonical for `rusty_ffmpeg`, while retaining suffixed
/// linker flags in `Libs` and `Libs.private`.
fn normalize_ffmpeg_pkg_config(prefix: &Path) -> Result<(), XtaskError> {
    let dir = prefix.join("lib").join("pkgconfig");
    let entries = std::fs::read_dir(&dir).map_err(|source| XtaskError::Io {
        path: dir.clone(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| XtaskError::Io {
            path: dir.clone(),
            source,
        })?;
        let path = entry.path();
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(canonical) = name.strip_suffix("-reframe.pc") else {
            continue;
        };
        if !canonical.starts_with("libav") && !canonical.starts_with("libsw") {
            continue;
        }
        let contents = std::fs::read_to_string(&path).map_err(|source| XtaskError::Io {
            path: path.clone(),
            source,
        })?;
        let normalized = contents
            .lines()
            .map(|line| {
                let Some((key, value)) = line.split_once(':') else {
                    return line.to_owned();
                };
                if ["Name", "Requires", "Requires.private", "Conflicts"].contains(&key) {
                    format!("{key}:{}", value.replace("-reframe", ""))
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let output = dir.join(format!("{canonical}.pc"));
        std::fs::write(&output, normalized).map_err(|source| XtaskError::Io {
            path: output,
            source,
        })?;
        std::fs::remove_file(&path).map_err(|source| XtaskError::Io { path, source })?;
    }
    Ok(())
}

/// Builds every pinned library, then FFmpeg, then verifies the result is LGPL-clean.
pub fn build(manifest_text: &str, options: &BuildOptions) -> Result<(), XtaskError> {
    let manifest = Manifest::parse(manifest_text)?;
    if options.target != host_triple()? {
        return Err(XtaskError::CrossBuild(options.target.clone()));
    }
    let layout = Layout::new(&options.repo_root, &options.target);
    let args = ffmpeg_configure_args(&manifest, &options.target, &layout.prefix)?;
    let want = stamp(manifest_text, &args, &layout.prefix)?;
    let stamp_path = layout.prefix.join(".reframe-stamp");
    if !options.force && std::fs::read_to_string(&stamp_path).is_ok_and(|s| s.trim() == want) {
        println!(
            "FFmpeg {} already built at {}",
            manifest.ffmpeg.version,
            layout.prefix.display()
        );
        normalize_ffmpeg_pkg_config(&layout.prefix)?;
        return crate::verify::verify_prefix(&layout.prefix).map(|_| ());
    }
    let _ = std::fs::remove_dir_all(&layout.prefix);
    let _ = std::fs::remove_dir_all(&layout.work);
    let pkg_path = layout.prefix.join("lib").join("pkgconfig");
    let pkg_path = pkg_path.to_string_lossy().into_owned();

    for lib in &manifest.lib {
        println!("==> {} {}", lib.name, lib.version);
        let archive = fetch::fetch(&lib.name, &lib.url, &lib.sha256, &layout.downloads)?;
        extract(&archive, &layout.work)?;
        build_lib(
            lib,
            &layout.work.join(&lib.dir),
            &layout.prefix,
            options.jobs,
            &pkg_path,
        )?;
    }

    println!("==> ffmpeg {}", manifest.ffmpeg.version);
    let src = &manifest.ffmpeg;
    let archive = fetch::fetch("ffmpeg", &src.url, &src.sha256, &layout.downloads)?;
    extract(&archive, &layout.work)?;
    let dir = layout.work.join(&src.dir);
    let mut configure = Command::new("./configure");
    configure
        .current_dir(&dir)
        .args(&args)
        .env("PKG_CONFIG_LIBDIR", &pkg_path)
        .env("PKG_CONFIG_PATH", &pkg_path);
    run(&mut configure)?;
    run(Command::new("make")
        .current_dir(&dir)
        .args(["-j", &options.jobs.to_string()]))?;
    run(Command::new("make").current_dir(&dir).arg("install"))?;

    normalize_ffmpeg_pkg_config(&layout.prefix)?;
    crate::verify::verify_prefix(&layout.prefix)?;
    std::fs::write(&stamp_path, want).map_err(|source| XtaskError::Io {
        path: stamp_path,
        source,
    })?;
    let _ = std::fs::remove_dir_all(&layout.work);
    println!(
        "FFmpeg {} installed at {}",
        manifest.ffmpeg.version,
        layout.prefix.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest::parse(include_str!("../../../vendor/ffmpeg.toml")).unwrap()
    }

    #[test]
    fn host_is_parsed_from_rustc_output() {
        assert_eq!(
            parse_host("rustc 1\nhost: aarch64-apple-darwin\nrelease: 1\n").unwrap(),
            "aarch64-apple-darwin"
        );
        assert!(matches!(
            parse_host("rustc 1\n"),
            Err(XtaskError::UnknownHost)
        ));
        assert!(matches!(
            parse_host("host: \n"),
            Err(XtaskError::UnknownHost)
        ));
        assert!(!host_triple().unwrap().is_empty());
    }

    #[test]
    fn configure_args_are_lgpl_shared_and_hermetic() {
        let args =
            ffmpeg_configure_args(&manifest(), "aarch64-apple-darwin", Path::new("/p")).unwrap();
        assert_eq!(args[0], "--prefix=/p");
        assert!(args.contains(&"--build-suffix=-reframe".to_owned()));
        for must in [
            "--disable-gpl",
            "--disable-nonfree",
            "--disable-programs",
            "--disable-network",
            "--disable-doc",
            "--enable-shared",
            "--enable-videotoolbox",
            "--disable-autodetect",
        ] {
            assert!(args.iter().any(|a| a == must), "{must}");
        }
        assert!(
            crate::verify::license_violations("LGPL version 2.1 or later", &args.join(" "))
                .is_empty()
        );
        for lib in &manifest().lib {
            assert!(args.contains(&lib.ffmpeg_flag));
        }
    }

    #[test]
    fn every_supported_platform_uses_the_suffix() {
        for target in [
            "aarch64-apple-darwin",
            "aarch64-apple-ios",
            "x86_64-pc-windows-msvc",
            "x86_64-unknown-linux-gnu",
            "aarch64-linux-android",
        ] {
            let args = ffmpeg_configure_args(&manifest(), target, Path::new("/p")).unwrap();
            assert!(
                args.iter().any(|arg| arg == "--build-suffix=-reframe"),
                "{target}"
            );
        }
    }

    #[test]
    fn configure_args_reject_unknown_targets() {
        assert!(
            ffmpeg_configure_args(&manifest(), "wasm32-unknown-unknown", Path::new("/p")).is_err()
        );
    }

    #[test]
    fn stamp_changes_with_manifest_or_args() {
        let p = Path::new("/p");
        let a = stamp("m", &["x".to_owned()], p).unwrap();
        assert_eq!(a, stamp("m", &["x".to_owned()], p).unwrap());
        assert_ne!(a, stamp("m2", &["x".to_owned()], p).unwrap());
        assert_ne!(a, stamp("m", &["y".to_owned()], p).unwrap());
        let at = |dir: &str| stamp("m", &[format!("--prefix={dir}")], Path::new(dir)).unwrap();
        assert_eq!(at("/a"), at("/b"));
    }

    #[test]
    fn layout_is_per_target_under_vendor() {
        let l = Layout::new(Path::new("/r"), "t");
        assert_eq!(l.prefix, Path::new("/r/vendor/ffmpeg/t"));
        assert_eq!(l.work, Path::new("/r/.cache/ffmpeg-build/t"));
        assert_eq!(l.downloads, Path::new("/r/.cache/downloads"));
    }

    #[test]
    fn run_reports_failures_and_missing_programs() {
        run(&mut Command::new("true")).unwrap();
        assert!(matches!(
            run(&mut Command::new("false")),
            Err(XtaskError::CommandFailed { .. })
        ));
        assert!(matches!(
            run(&mut Command::new("definitely-not-a-program-xyz")),
            Err(XtaskError::CommandStart { .. })
        ));
    }

    #[test]
    fn cross_builds_are_refused_before_any_download() {
        let dir = tempfile::tempdir().unwrap();
        let options = BuildOptions {
            repo_root: dir.path().to_path_buf(),
            target: "aarch64-linux-android".to_owned(),
            jobs: 1,
            force: false,
        };
        let text = include_str!("../../../vendor/ffmpeg.toml");
        assert!(matches!(
            build(text, &options),
            Err(XtaskError::CrossBuild(_))
        ));
        assert!(matches!(
            build("junk [[", &options),
            Err(XtaskError::Manifest(_))
        ));
    }

    #[test]
    fn extract_unpacks_a_tarball() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("pkg")).unwrap();
        std::fs::write(dir.path().join("pkg/f"), b"x").unwrap();
        run(Command::new("tar")
            .current_dir(dir.path())
            .args(["-cf", "a.tar", "pkg"]))
        .unwrap();
        extract(&dir.path().join("a.tar"), &dir.path().join("out")).unwrap();
        assert!(dir.path().join("out/pkg/f").is_file());
        assert!(extract(&dir.path().join("missing.tar"), &dir.path().join("out2")).is_err());
    }

    #[test]
    fn pkg_config_packages_stay_canonical_but_link_suffixed_libs() {
        let dir = tempfile::tempdir().unwrap();
        let pkgconfig = dir.path().join("lib/pkgconfig");
        std::fs::create_dir_all(&pkgconfig).unwrap();
        std::fs::write(
            pkgconfig.join("libavcodec-reframe.pc"),
            "Name: libavcodec-reframe\nRequires.private: libswresample-reframe >= 7\nLibs: -lavcodec-reframe\n",
        )
        .unwrap();
        std::fs::write(
            pkgconfig.join("libswresample-reframe.pc"),
            "Name: libswresample-reframe\nLibs: -lswresample-reframe\n",
        )
        .unwrap();
        normalize_ffmpeg_pkg_config(dir.path()).unwrap();
        assert!(!pkgconfig.join("libavcodec-reframe.pc").exists());
        let codec = std::fs::read_to_string(pkgconfig.join("libavcodec.pc")).unwrap();
        assert!(codec.contains("Name: libavcodec\n"));
        assert!(codec.contains("Requires.private: libswresample >= 7\n"));
        assert!(codec.contains("Libs: -lavcodec-reframe\n"));
    }
}
