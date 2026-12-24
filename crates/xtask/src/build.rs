//! Builds the pinned codec libraries and FFmpeg into `vendor/ffmpeg/<target>/`.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::XtaskError;
use crate::fetch;
use crate::licenses::FFMPEG_TEXTS;
use crate::manifest::{BuildKind, Lib, Manifest};
use crate::platform;

pub struct BuildOptions {
    pub repo_root: PathBuf,
    pub target: String,
    pub jobs: usize,
    pub force: bool,
    /// Compile, even when there is a ready-made build.
    pub compile: bool,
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

/// A host tool resolved the way the build scripts resolve it. On Windows `CreateProcess` finds Windows'
/// own `tar.exe` and `curl.exe` before the MSYS2 ones on `PATH`, so the call goes through MSYS2's `sh`,
/// which searches only its own `PATH`.
pub(crate) fn host_tool(name: &str) -> Command {
    if cfg!(windows) {
        let mut command = Command::new("sh");
        command.args(["-c", r#"exec "$0" "$@""#, name]);
        command
    } else {
        Command::new(name)
    }
}

/// A path as the build tools expect it. On Windows the tools run under MSYS2 and read `\\` in an
/// argument as an escape, so every path handed to `configure`, `make` or `cmake` uses `/`.
pub(crate) fn tool_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A `configure` script launched from `dir`. Windows cannot execute a shebang script directly.
fn configure_command(dir: &Path) -> Command {
    let mut command = if cfg!(windows) {
        let mut sh = Command::new("sh");
        sh.arg("./configure");
        sh
    } else {
        Command::new("./configure")
    };
    command.current_dir(dir);
    command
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

/// The complete `./configure` argument list for FFmpeg. Libraries skipped for `target` drop
/// their `ffmpeg_flag`; a cross build names the target compiler and folds the arch, deployment
/// target and sysroot flags into the include/lib searches.
pub fn ffmpeg_configure_args(
    manifest: &Manifest,
    target: &str,
    prefix: &Path,
    cross: Option<&platform::CrossSpec>,
) -> Result<Vec<String>, XtaskError> {
    let mut args = vec![format!("--prefix={}", tool_path(prefix))];
    args.extend(platform::COMMON.iter().map(|s| (*s).to_owned()));
    args.extend(platform::platform_flags(target)?);
    args.extend(
        manifest
            .lib
            .iter()
            .filter(|l| l.skipped_on(target).is_none())
            .map(|l| l.ffmpeg_flag.clone()),
    );
    let include = format!("-I{}", tool_path(&prefix.join("include")));
    let libdir = format!("-L{}", tool_path(&prefix.join("lib")));
    match cross {
        None => {
            args.push(format!("--extra-cflags={include}"));
            args.push(format!("--extra-ldflags={libdir}"));
        }
        Some(x) => {
            args.push(format!("--cc={}", x.cc));
            args.push(format!("--cxx={}", x.cxx));
            args.push(format!("--extra-cflags={} {include}", x.cross_flags));
            args.push(format!("--extra-ldflags={} {libdir}", x.cross_flags));
            args.extend(x.configure_extra.iter().cloned());
        }
    }
    Ok(args)
}

/// Identifies a build by the manifest and the configure switches; the install location is not
/// part of it, so moving the checkout does not force a rebuild.
fn stamp(manifest_text: &str, args: &[String], prefix: &Path) -> Result<String, XtaskError> {
    let mut input = manifest_text.as_bytes().to_vec();
    let prefix = tool_path(prefix);
    for arg in args {
        input.extend(arg.replace(prefix.as_str(), "<prefix>").as_bytes());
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
    let mut tar = host_tool("tar");
    if cfg!(windows) {
        // GNU tar reads the `D:` of `D:/a/b` as a remote host name.
        tar.arg("--force-local");
    }
    run(tar
        .arg("-xf")
        .arg(tool_path(archive))
        .arg("-C")
        .arg(tool_path(into)))
}

/// Copies a component's licence files from its unpacked source to where `licenses` finds them.
fn keep_licences(
    work: &Path,
    prefix: &Path,
    dir: &str,
    files: &[String],
) -> Result<(), XtaskError> {
    let from = work.join(dir);
    let to = prefix.join(FFMPEG_TEXTS).join(dir);
    for file in files {
        let (source, target) = (from.join(file), to.join(file));
        let folder = target.parent().unwrap_or(&to);
        std::fs::create_dir_all(folder).map_err(io_error(folder))?;
        std::fs::copy(&source, &target).map_err(io_error(&source))?;
    }
    Ok(())
}

/// The licence texts of every pinned source, without building anything.
#[cfg(test)]
pub(crate) fn keep_all_licences(
    manifest: &Manifest,
    root: &Path,
    target: &str,
    prefix: &Path,
) -> Result<(), XtaskError> {
    let layout = Layout::new(root, target);
    let work = prefix.join("sources");
    let keep = |name: &str, url: &str, sha256: &str, dir: &str, files: &[String]| {
        let archive = fetch::fetch(name, url, sha256, &layout.downloads)?;
        extract(&archive, &work)?;
        keep_licences(&work, prefix, dir, files)
    };
    let main = &manifest.ffmpeg;
    keep(
        "ffmpeg",
        &main.url,
        &main.sha256,
        &main.dir,
        &main.license_files,
    )?;
    for lib in &manifest.lib {
        keep(
            &lib.name,
            &lib.url,
            &lib.sha256,
            &lib.dir,
            &lib.license_files,
        )?;
    }
    Ok(())
}

fn build_lib(
    lib: &Lib,
    src: &Path,
    prefix: &Path,
    jobs: usize,
    toolchain: &Toolchain,
    pkg_path: &str,
) -> Result<(), XtaskError> {
    let jobs = jobs.to_string();
    let with_env = |c: &mut Command| {
        c.env("PKG_CONFIG_PATH", pkg_path);
        toolchain.apply_env(c);
    };
    match lib.build {
        BuildKind::Autotools => {
            let mut configure = configure_command(src);
            configure
                .arg(format!("--prefix={}", tool_path(prefix)))
                .args(&lib.args)
                .args(autotools_cross_args(lib, toolchain.cross.as_ref()));
            with_env(&mut configure);
            run(&mut configure)?;
            run(Command::new("make")
                .current_dir(src)
                .env("PATH", &toolchain.path))?;
            run(Command::new("make")
                .current_dir(src)
                .env("PATH", &toolchain.path)
                .arg("install"))
        }
        BuildKind::Cmake => {
            let build = src.join("reframe-build");
            let mut configure = Command::new("cmake");
            configure
                .arg("-S")
                .arg(src)
                .arg("-B")
                .arg(&build)
                .arg(format!("-DCMAKE_INSTALL_PREFIX={}", tool_path(prefix)))
                .arg("-DCMAKE_INSTALL_LIBDIR=lib")
                .arg("-DCMAKE_BUILD_TYPE=Release")
                .args(&lib.args)
                .args(
                    toolchain
                        .cross
                        .as_ref()
                        .map(|x| x.cmake_args.clone())
                        .unwrap_or_default(),
                );
            with_env(&mut configure);
            run(&mut configure)?;
            run(Command::new("cmake")
                .arg("--build")
                .arg(&build)
                .env("PATH", &toolchain.path)
                .args(["--parallel", &jobs]))?;
            run(Command::new("cmake")
                .arg("--install")
                .arg(&build)
                .env("PATH", &toolchain.path))
        }
        BuildKind::Make => {
            let mut make = Command::new("make");
            make.current_dir(src)
                .args(["-j", &jobs])
                .arg(format!("PREFIX={}", tool_path(prefix)))
                .args(&lib.args)
                .args(
                    toolchain
                        .cross
                        .as_ref()
                        .map(|x| x.make_overrides.clone())
                        .unwrap_or_default(),
                );
            with_env(&mut make);
            run(&mut make)
        }
    }
}

/// The distribution's pkg-config search path. FFmpeg's Linux hardware back ends (VA-API, the NVIDIA
/// codec headers) are found through it, since the pinned build otherwise sees only its own prefix.
fn system_pkg_config_path() -> String {
    Command::new("pkg-config")
        .args(["--variable=pc_path", "pkg-config"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| {
            "/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/lib/pkgconfig:/usr/share/pkgconfig".to_owned()
        })
}

/// Cross additions to an autotools `configure`. libvpx is not autotools: it takes a `--target`
/// from its own platform list (`x86_64-iphonesimulator-gcc`) instead of `--host`.
fn autotools_cross_args(lib: &Lib, cross: Option<&platform::CrossSpec>) -> Vec<String> {
    match cross {
        None => Vec::new(),
        Some(x) if lib.name == "libvpx" => vec![format!("--target={}", x.vpx_target)],
        Some(x) => vec![format!("--host={}", x.autotools_host)],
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

/// The toolchain a build runs under: the host compiler, or Xcode's with the cross flags for
/// one of the supported iOS targets. `path` is the `PATH` every build command runs with
/// (nasm's directory in front for the x86 targets that need it for asm).
#[derive(Debug, Clone)]
pub struct Toolchain {
    pub cross: Option<platform::CrossSpec>,
    pub path: String,
}

impl Toolchain {
    fn host() -> Toolchain {
        Toolchain {
            cross: None,
            path: std::env::var("PATH").unwrap_or_default(),
        }
    }

    fn apply_env(&self, command: &mut Command) {
        command.env("PATH", &self.path);
        if let Some(x) = &self.cross {
            command.env("CC", &x.cc).env("CXX", &x.cxx);
            command.envs(x.extra_env.iter().map(|(k, v)| (k, v)));
        }
    }

    /// Resolves Xcode's clang and the target SDK for `triple`, and puts nasm (the x86 assembler
    /// libaom, openh264 and FFmpeg need) in front of `PATH` when it is installed.
    fn resolve(triple: &str) -> Result<Toolchain, XtaskError> {
        let clang = capture(Command::new("xcrun").args(["-f", "clang"]))?
            .trim()
            .to_owned();
        let sdk = capture(
            Command::new("xcrun")
                .arg("--sdk")
                .arg(platform::sdk_name(triple)?)
                .arg("--show-sdk-path"),
        )?
        .trim()
        .to_owned();
        let mut path = std::env::var("PATH").unwrap_or_default();
        if triple.starts_with("x86_64")
            && let Ok(nasm) = capture(Command::new("which").arg("nasm"))
            && let Some(dir) = PathBuf::from(nasm.trim()).parent()
        {
            path = format!("{}:{}", dir.display(), path);
        }
        Ok(Toolchain {
            cross: Some(platform::cross_spec(triple, &clang, &sdk)?),
            path,
        })
    }

    /// Resolves the NDK for Android arm64: `ANDROID_NDK_ROOT`, and its LLVM toolchain's `bin`
    /// (compiler wrappers named after the API level, `llvm-ar` and friends) in front of `PATH`.
    fn resolve_android() -> Result<Toolchain, XtaskError> {
        let ndk = std::env::var("ANDROID_NDK_ROOT").map_err(|_| {
            XtaskError::CrossBuild("ANDROID_NDK_ROOT is not set (see scripts/qt-env.sh)".to_owned())
        })?;
        let host = if cfg!(target_os = "macos") {
            "darwin-x86_64" // also on Apple silicon
        } else {
            "linux-x86_64"
        };
        let bin = format!("{ndk}/toolchains/llvm/prebuilt/{host}/bin");
        let clang = format!(
            "{bin}/aarch64-linux-android{}-clang",
            platform::ANDROID_API_LEVEL
        );
        if !Path::new(&clang).is_file() {
            return Err(XtaskError::CrossBuild(format!(
                "no NDK compiler at {clang}"
            )));
        }
        let path = format!("{bin}:{}", std::env::var("PATH").unwrap_or_default());
        Ok(Toolchain {
            cross: Some(platform::cross_spec(
                platform::ANDROID_TARGET,
                &clang,
                &ndk,
            )?),
            path,
        })
    }

    /// The toolchain for `target`: the host's, Xcode's for a cross-buildable iOS triple, or the
    /// NDK's for Android arm64. Anything else is refused before any download.
    fn for_target(target: &str) -> Result<Toolchain, XtaskError> {
        if target == host_triple()? {
            Ok(Toolchain::host())
        } else if target == platform::ANDROID_TARGET {
            Toolchain::resolve_android()
        } else if platform::is_supported_cross_target(target) {
            Toolchain::resolve(target)
        } else {
            Err(XtaskError::CrossBuild(target.to_owned()))
        }
    }
}

/// Runs `command` to completion and returns its trimmed stdout.
fn capture(command: &mut Command) -> Result<String, XtaskError> {
    let text = format!("{command:?}");
    let output = command
        .output()
        .map_err(|source| XtaskError::CommandStart {
            command: text.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(XtaskError::CommandFailed {
            command: text,
            status: output.status.to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A suffixed FFmpeg dylib file name split into its library name and dotted version:
/// `libavcodec-reframe.63.24.100.dylib` is `("libavcodec-reframe", "63.24.100")`. Anything that is
/// not a `-reframe` library with a numeric version is `None`.
fn split_dylib_name(file_name: &str) -> Option<(&str, String)> {
    let stem = file_name.strip_suffix(".dylib")?;
    let mut parts = stem.split('.');
    let base = parts.next()?;
    let version: Vec<&str> = parts.collect();
    let numeric = |part: &&str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    (base.contains("-reframe") && !version.is_empty() && version.iter().all(numeric))
        .then(|| (base, version.join(".")))
}

/// The `@rpath` install name an FFmpeg library has once it is packaged as a framework:
/// `@rpath/libavcodec-reframe.framework/libavcodec-reframe`. iOS does not support standalone
/// third-party `.dylib` files in an app, only frameworks (Apple, "Placing content in a bundle").
/// Versioned and major-version file names fold down to the same name; anything that is not a
/// suffixed version name stays `None`.
pub fn framework_install_name(file_name: &str) -> Option<String> {
    let (base, _) = split_dylib_name(file_name)?;
    Some(format!("@rpath/{base}.framework/{base}"))
}

/// The `install_name_tool` rewrites that point a library's dependencies at the framework install
/// names: every `otool -L` line naming a suffixed dylib, by absolute path or by an old
/// `@rpath/<name>.<major>.dylib`, becomes its framework install name. System libraries and
/// frameworks, and dependencies already rewritten, are left alone (so the step is idempotent).
pub fn framework_rewrites(dependency_lines: &[String]) -> Vec<(String, String)> {
    dependency_lines
        .iter()
        .filter_map(|line| {
            let path = line.trim().split(' ').next()?;
            if !(path.starts_with('/') || path.starts_with("@rpath/")) {
                return None;
            }
            let new = framework_install_name(path.rsplit('/').next()?)?;
            (new != path).then(|| (path.to_owned(), new))
        })
        .collect()
}

/// The `Info.plist` of one FFmpeg framework. The bundle identifier is `surf.reframe.ffmpeg.<name>`
/// (`avcodec`, `avutil`, ...); `platform_name` is `iPhoneOS` or `iPhoneSimulator`.
pub fn framework_info_plist(base: &str, version: &str, platform_name: &str) -> String {
    let short = base.strip_prefix("lib").unwrap_or(base);
    let short = short.strip_suffix("-reframe").unwrap_or(short);
    let minimum = platform::IOS_DEPLOYMENT_TARGET;
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>CFBundleDevelopmentRegion</key><string>en</string>\n\
         \t<key>CFBundleExecutable</key><string>{base}</string>\n\
         \t<key>CFBundleIdentifier</key><string>surf.reframe.ffmpeg.{short}</string>\n\
         \t<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>\n\
         \t<key>CFBundleName</key><string>{base}</string>\n\
         \t<key>CFBundlePackageType</key><string>FMWK</string>\n\
         \t<key>CFBundleShortVersionString</key><string>{version}</string>\n\
         \t<key>CFBundleVersion</key><string>{version}</string>\n\
         \t<key>CFBundleSupportedPlatforms</key><array><string>{platform_name}</string></array>\n\
         \t<key>MinimumOSVersion</key><string>{minimum}</string>\n\
         </dict>\n\
         </plist>\n"
    )
}

pub(crate) fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> XtaskError + '_ {
    move |source| XtaskError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Builds `<prefix>/Frameworks/<name>.framework/{<name>,Info.plist}` for each real dylib: the
/// binary is a copy of the dylib (so it carries the framework install name written beforehand)
/// and the bundle is flat, the iOS framework layout. Rebuilt from scratch on every call.
fn assemble_frameworks(
    prefix: &Path,
    dylibs: &[PathBuf],
    platform_name: &str,
) -> Result<(), XtaskError> {
    let root = prefix.join("Frameworks");
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(io_error(&root))?;
    }
    for dylib in dylibs {
        let file_name = dylib.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some((base, version)) = split_dylib_name(file_name) else {
            continue;
        };
        let framework = root.join(format!("{base}.framework"));
        std::fs::create_dir_all(&framework).map_err(io_error(&framework))?;
        let binary = framework.join(base);
        std::fs::copy(dylib, &binary).map_err(io_error(&binary))?;
        let plist = framework.join("Info.plist");
        std::fs::write(&plist, framework_info_plist(base, &version, platform_name))
            .map_err(io_error(&plist))?;
    }
    Ok(())
}

/// Packages the installed FFmpeg dylibs as iOS frameworks: rewrites their install names (and
/// the dependencies between them) to `@rpath/<name>.framework/<name>`, then assembles
/// `<prefix>/Frameworks/*.framework`. The app links the dylibs in `lib/` (the linker records the
/// framework install name) and embeds the frameworks, so FFmpeg stays shared-linked (invariant
/// 7). Only the real files are rewritten; the versioned and unsuffixed names are symlinks FFmpeg
/// installs alongside them. The host build keeps the absolute names `macdeployqt` expects.
/// Idempotent, so the already-built fast path runs it too.
fn package_ffmpeg_frameworks(prefix: &Path, platform_name: &str) -> Result<(), XtaskError> {
    let lib = prefix.join("lib");
    let entries = std::fs::read_dir(&lib).map_err(io_error(&lib))?;
    let mut dylibs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|t| !t.is_symlink()))
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .and_then(split_dylib_name)
                .is_some()
        })
        .collect();
    dylibs.sort();
    for dylib in &dylibs {
        let name = dylib.file_name().unwrap_or_default();
        let id = framework_install_name(&name.to_string_lossy()).unwrap_or_default();
        run(Command::new("install_name_tool")
            .arg("-id")
            .arg(&id)
            .arg(dylib))?;
        let output = capture(Command::new("otool").arg("-L").arg(dylib))?;
        let lines: Vec<String> = output.lines().skip(1).map(str::to_owned).collect();
        for (old, new) in framework_rewrites(&lines) {
            run(Command::new("install_name_tool")
                .arg("-change")
                .arg(old)
                .arg(new)
                .arg(dylib))?;
        }
    }
    assemble_frameworks(prefix, &dylibs, platform_name)
}

/// `vendor/ffmpeg/host` leads to the build for this computer, so that `.cargo/config.toml` can name it
/// on every one. Windows does not read it: there the scripts name the folders.
fn link_host(prefix: &Path, target: &str) -> Result<(), XtaskError> {
    #[cfg(unix)]
    if target == host_triple()? {
        let link = prefix.with_file_name("host");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(target, &link).map_err(io_error(&link))?;
    }
    #[cfg(not(unix))]
    let _ = (prefix, target);
    Ok(())
}

/// Builds every pinned library, then FFmpeg, then verifies the result is LGPL-clean. The host
/// target and the cross-buildable iOS targets (see `platform::CROSS_TARGETS`) are allowed.
pub fn build(manifest_text: &str, options: &BuildOptions) -> Result<(), XtaskError> {
    let manifest = Manifest::parse(manifest_text)?;
    let toolchain = Toolchain::for_target(&options.target)?;
    let layout = Layout::new(&options.repo_root, &options.target);
    let args = ffmpeg_configure_args(
        &manifest,
        &options.target,
        &layout.prefix,
        toolchain.cross.as_ref(),
    )?;
    let want = stamp(manifest_text, &args, &layout.prefix)?;
    let stamp_path = layout.prefix.join(crate::prebuilt::STAMP);
    if !options.force && std::fs::read_to_string(&stamp_path).is_ok_and(|s| s.trim() == want) {
        println!(
            "FFmpeg {} already built at {}",
            manifest.ffmpeg.version,
            layout.prefix.display()
        );
        if platform::os_of(&options.target)? == platform::Os::Ios {
            package_ffmpeg_frameworks(
                &layout.prefix,
                platform::ios_platform_name(&options.target)?,
            )?;
        }
        normalize_ffmpeg_pkg_config(&layout.prefix)?;
        link_host(&layout.prefix, &options.target)?;
        return crate::verify::verify_prefix(&layout.prefix).map(|_| ());
    }
    let shared = options.repo_root.join("vendor/ffmpeg");
    if !options.force && shared.is_symlink() {
        // Another checkout's folder: replacing the build would break every checkout that uses it.
        return Err(XtaskError::SharedBuild(shared));
    }
    if !options.compile && !options.force {
        let path = options.repo_root.join(crate::prebuilt::LIST);
        let list = std::fs::read_to_string(&path).map_err(io_error(&path))?;
        if let Some(ready) = crate::prebuilt::find(&list, &options.target, &want)? {
            crate::prebuilt::install(&ready, &layout)?;
            link_host(&layout.prefix, &options.target)?;
            return crate::verify::verify_prefix(&layout.prefix).map(|_| ());
        }
        println!(
            "no ready-made build for {}: compiling, which takes a while",
            options.target
        );
    }
    let _ = std::fs::remove_dir_all(&layout.prefix);
    let _ = std::fs::remove_dir_all(&layout.work);
    let pkg_path = layout.prefix.join("lib").join("pkgconfig");
    let pkg_path = tool_path(&pkg_path);
    let ffmpeg_pkg_libdir = if platform::os_of(&options.target)? == platform::Os::Linux {
        format!("{pkg_path}:{}", system_pkg_config_path())
    } else {
        pkg_path.clone()
    };

    for lib in &manifest.lib {
        if let Some(reason) = lib.skipped_on(&options.target) {
            println!("==> {} {} skipped: {}", lib.name, lib.version, reason);
            continue;
        }
        println!("==> {} {}", lib.name, lib.version);
        let archive = fetch::fetch(&lib.name, &lib.url, &lib.sha256, &layout.downloads)?;
        extract(&archive, &layout.work)?;
        build_lib(
            lib,
            &layout.work.join(&lib.dir),
            &layout.prefix,
            options.jobs,
            &toolchain,
            &pkg_path,
        )?;
        keep_licences(&layout.work, &layout.prefix, &lib.dir, &lib.license_files)?;
    }

    println!("==> ffmpeg {}", manifest.ffmpeg.version);
    let src = &manifest.ffmpeg;
    let archive = fetch::fetch("ffmpeg", &src.url, &src.sha256, &layout.downloads)?;
    extract(&archive, &layout.work)?;
    let dir = layout.work.join(&src.dir);
    let mut configure = configure_command(&dir);
    configure
        .args(&args)
        .env("PKG_CONFIG_LIBDIR", &ffmpeg_pkg_libdir)
        .env("PKG_CONFIG_PATH", &pkg_path);
    toolchain.apply_env(&mut configure);
    run(&mut configure)?;
    run(Command::new("make")
        .current_dir(&dir)
        .env("PATH", &toolchain.path)
        .args(["-j", &options.jobs.to_string()]))?;
    run(Command::new("make")
        .current_dir(&dir)
        .env("PATH", &toolchain.path)
        .arg("install"))?;
    keep_licences(&layout.work, &layout.prefix, &src.dir, &src.license_files)?;

    if platform::os_of(&options.target)? == platform::Os::Ios {
        package_ffmpeg_frameworks(
            &layout.prefix,
            platform::ios_platform_name(&options.target)?,
        )?;
    }
    normalize_ffmpeg_pkg_config(&layout.prefix)?;
    link_host(&layout.prefix, &options.target)?;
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
            ffmpeg_configure_args(&manifest(), "aarch64-apple-darwin", Path::new("/p"), None)
                .unwrap();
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

    fn ios_cross() -> platform::CrossSpec {
        platform::cross_spec("x86_64-apple-ios", "/usr/bin/clang", "/sdk").unwrap()
    }

    #[test]
    fn cross_configure_args_name_the_toolchain_and_stay_lgpl() {
        let cross = ios_cross();
        let args = ffmpeg_configure_args(
            &manifest(),
            "x86_64-apple-ios",
            Path::new("/p"),
            Some(&cross),
        )
        .unwrap();
        assert!(
            args.contains(&format!("--cc={}", cross.cc)),
            "--cc must name the target compiler"
        );
        assert!(args.contains(&"--enable-cross-compile".to_owned()));
        assert!(args.contains(&"--target-os=darwin".to_owned()));
        assert!(args.contains(&"--arch=x86_64".to_owned()));
        let cflags = args
            .iter()
            .find(|a| a.starts_with("--extra-cflags="))
            .unwrap();
        assert!(cflags.contains("-arch x86_64"), "{cflags}");
        assert!(cflags.contains("-isysroot /sdk"), "{cflags}");
        assert!(cflags.contains("-I/p/include"), "{cflags}");
        let ldflags = args
            .iter()
            .find(|a| a.starts_with("--extra-ldflags="))
            .unwrap();
        assert!(ldflags.contains("-L/p/lib"), "{ldflags}");
        assert!(
            crate::verify::license_violations("LGPL version 2.1 or later", &args.join(" "))
                .is_empty()
        );
        for lib in &manifest().lib {
            assert!(args.contains(&lib.ffmpeg_flag), "{}", lib.ffmpeg_flag);
        }
    }

    #[test]
    fn skipped_libraries_drop_their_ffmpeg_flag_for_that_target_only() {
        let mut manifest = manifest();
        manifest.lib[0]
            .skip
            .insert("x86_64-apple-ios".to_owned(), "needs meson".to_owned());
        let skipped = &manifest.lib[0].ffmpeg_flag;
        let cross = ios_cross();
        let args =
            ffmpeg_configure_args(&manifest, "x86_64-apple-ios", Path::new("/p"), Some(&cross))
                .unwrap();
        assert!(!args.contains(skipped), "{skipped} must be dropped");
        let host_args =
            ffmpeg_configure_args(&manifest, "aarch64-apple-darwin", Path::new("/p"), None)
                .unwrap();
        assert!(host_args.contains(skipped), "{skipped} stays on the host");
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
            let args = ffmpeg_configure_args(&manifest(), target, Path::new("/p"), None).unwrap();
            assert!(
                args.iter().any(|arg| arg == "--build-suffix=-reframe"),
                "{target}"
            );
        }
    }

    #[test]
    fn configure_args_reject_unknown_targets() {
        assert!(
            ffmpeg_configure_args(&manifest(), "wasm32-unknown-unknown", Path::new("/p"), None)
                .is_err()
        );
    }

    #[test]
    fn autotools_cross_args_follow_the_library_configure_dialect() {
        let cross = ios_cross();
        let vpx = Lib {
            name: "libvpx".to_owned(),
            ..manifest().lib[0].clone()
        };
        assert_eq!(
            autotools_cross_args(&vpx, Some(&cross)),
            vec!["--target=x86_64-iphonesimulator-gcc".to_owned()]
        );
        let opus = Lib {
            name: "opus".to_owned(),
            ..manifest().lib[0].clone()
        };
        assert_eq!(
            autotools_cross_args(&opus, Some(&cross)),
            vec!["--host=x86_64-apple-darwin".to_owned()]
        );
        assert!(autotools_cross_args(&opus, None).is_empty());
    }

    #[test]
    fn framework_rewrites_touch_only_the_suffixed_dylib_lines() {
        let lines: Vec<String> = [
            "/p/lib/libavcodec-reframe.63.dylib (compatibility version 63.0.0)",
            "@rpath/libavutil-reframe.61.dylib (compatibility version 61.0.0)",
            "@rpath/libswscale-reframe.framework/libswscale-reframe (compatibility version 10.0.0)",
            "/usr/lib/libz.1.dylib (compatibility version 1.0.0)",
            "/System/Library/Frameworks/CoreVideo.framework/Versions/A/CoreVideo",
            "@executable_path/Frameworks/libavutil-reframe.61.dylib",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        assert_eq!(
            framework_rewrites(&lines),
            vec![
                (
                    "/p/lib/libavcodec-reframe.63.dylib".to_owned(),
                    "@rpath/libavcodec-reframe.framework/libavcodec-reframe".to_owned()
                ),
                (
                    "@rpath/libavutil-reframe.61.dylib".to_owned(),
                    "@rpath/libavutil-reframe.framework/libavutil-reframe".to_owned()
                ),
            ]
        );
        assert!(framework_rewrites(&[]).is_empty());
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
    fn tool_paths_use_forward_slashes() {
        assert_eq!(
            tool_path(Path::new("D:\\a\\reframe\\vendor")),
            "D:/a/reframe/vendor"
        );
        assert_eq!(tool_path(Path::new("/r/vendor")), "/r/vendor");
    }

    #[test]
    fn framework_install_names_drop_the_version() {
        assert_eq!(
            framework_install_name("libavcodec-reframe.63.24.100.dylib").as_deref(),
            Some("@rpath/libavcodec-reframe.framework/libavcodec-reframe")
        );
        assert_eq!(
            framework_install_name("libswresample-reframe.7.dylib").as_deref(),
            Some("@rpath/libswresample-reframe.framework/libswresample-reframe")
        );
        assert_eq!(framework_install_name("libavcodec-reframe.dylib"), None);
        assert_eq!(framework_install_name("libavcodec.63.dylib"), None);
        assert_eq!(framework_install_name("libavcodec-reframe.6x.dylib"), None);
    }

    #[test]
    fn a_framework_is_a_flat_bundle_with_a_complete_plist() {
        let plist = framework_info_plist("libavcodec-reframe", "63.24.100", "iPhoneOS");
        for needle in [
            "<key>CFBundleExecutable</key><string>libavcodec-reframe</string>",
            "<key>CFBundleIdentifier</key><string>surf.reframe.ffmpeg.avcodec</string>",
            "<key>CFBundlePackageType</key><string>FMWK</string>",
            "<key>CFBundleShortVersionString</key><string>63.24.100</string>",
            "<key>CFBundleSupportedPlatforms</key><array><string>iPhoneOS</string></array>",
            "<key>MinimumOSVersion</key><string>16.0</string>",
        ] {
            assert!(plist.contains(needle), "{needle}\n{plist}");
        }

        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let real = lib.join("libavutil-reframe.61.7.100.dylib");
        std::fs::write(&real, b"mach-o stand-in").unwrap();
        let stray = lib.join("libz.1.dylib");
        std::fs::write(&stray, b"not ffmpeg").unwrap();
        assemble_frameworks(dir.path(), &[real, stray], "iPhoneSimulator").unwrap();
        let framework = dir.path().join("Frameworks/libavutil-reframe.framework");
        assert_eq!(
            std::fs::read(framework.join("libavutil-reframe")).unwrap(),
            b"mach-o stand-in"
        );
        let plist = std::fs::read_to_string(framework.join("Info.plist")).unwrap();
        assert!(plist.contains("<string>iPhoneSimulator</string>"));
        assert!(plist.contains("61.7.100"));
        let frameworks: Vec<_> = std::fs::read_dir(dir.path().join("Frameworks"))
            .unwrap()
            .collect();
        assert_eq!(frameworks.len(), 1, "only FFmpeg libraries are packaged");
    }

    #[cfg(unix)]
    #[test]
    fn the_build_of_another_checkout_is_never_replaced_by_accident() {
        let dir = tempfile::tempdir().unwrap();
        let (owner, linked) = (dir.path().join("owner"), dir.path().join("linked"));
        let target = host_triple().unwrap();
        let library = owner.join("vendor/ffmpeg").join(&target).join("lib/kept");
        std::fs::create_dir_all(library.parent().unwrap()).unwrap();
        std::fs::write(&library, "built").unwrap();
        std::fs::create_dir_all(linked.join("vendor")).unwrap();
        std::os::unix::fs::symlink(owner.join("vendor/ffmpeg"), linked.join("vendor/ffmpeg"))
            .unwrap();
        let options = BuildOptions {
            repo_root: linked,
            target,
            jobs: 1,
            force: false,
            compile: false,
        };
        let text = include_str!("../../../vendor/ffmpeg.toml");
        assert!(matches!(
            build(text, &options),
            Err(XtaskError::SharedBuild(_))
        ));
        assert!(library.exists());
    }

    #[test]
    fn unsupported_cross_builds_are_refused_before_any_download() {
        let dir = tempfile::tempdir().unwrap();
        let options = BuildOptions {
            repo_root: dir.path().to_path_buf(),
            // No machine that runs these tests is this target, so it is always foreign.
            target: "x86_64-pc-windows-gnu".to_owned(),
            jobs: 1,
            force: false,
            compile: true,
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
        assert!(!dir.path().join("vendor").exists());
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
