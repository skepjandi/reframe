//! FFmpeg `configure` switches per target. Only the host target is built by `cargo xtask`;
//! the other rows are the documented, unexecuted starting point for each platform's build.

use crate::error::XtaskError;

/// Switches common to every target: LGPL only, shared, no programs, no network, no host
/// autodetection (so a stray Homebrew library can never be linked).
/// `--build-suffix` separates this pinned LGPL build from system FFmpeg installations.
pub const COMMON: &[&str] = &[
    "--enable-shared",
    "--disable-static",
    "--disable-gpl",
    "--disable-nonfree",
    "--disable-programs",
    "--disable-network",
    "--disable-doc",
    "--disable-debug",
    "--disable-autodetect",
    "--enable-pic",
    "--enable-zlib",
    "--build-suffix=-reframe",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Ios,
    Windows,
    Linux,
    Android,
}

pub fn os_of(triple: &str) -> Result<Os, XtaskError> {
    let os = if triple.contains("apple-ios") {
        Os::Ios
    } else if triple.contains("apple-darwin") {
        Os::MacOs
    } else if triple.contains("windows") {
        Os::Windows
    } else if triple.contains("android") {
        Os::Android
    } else if triple.contains("linux") {
        Os::Linux
    } else {
        return Err(XtaskError::UnsupportedTarget(triple.to_owned()));
    };
    Ok(os)
}

/// Hardware-acceleration and cross-compilation switches for `triple`.
pub fn platform_flags(triple: &str) -> Result<Vec<String>, XtaskError> {
    let arch = triple.split('-').next().unwrap_or("");
    let ffmpeg_arch = match arch {
        "aarch64" | "arm64" => "aarch64",
        "x86_64" => "x86_64",
        _ => return Err(XtaskError::UnsupportedTarget(triple.to_owned())),
    };
    let flags: Vec<&str> = match os_of(triple)? {
        Os::MacOs => vec!["--enable-videotoolbox", "--enable-audiotoolbox"],
        Os::Ios => vec![
            "--enable-cross-compile",
            "--target-os=darwin",
            "--enable-videotoolbox",
            "--enable-audiotoolbox",
        ],
        Os::Windows => vec![
            "--target-os=mingw32",
            "--enable-d3d11va",
            "--enable-dxva2",
            "--enable-mediafoundation",
        ],
        Os::Linux => vec![
            "--enable-vaapi",
            "--enable-ffnvcodec",
            "--enable-nvdec",
            "--enable-nvenc",
        ],
        Os::Android => vec![
            "--enable-cross-compile",
            "--target-os=android",
            "--enable-jni",
            "--enable-mediacodec",
        ],
    };
    let mut out: Vec<String> = flags.into_iter().map(str::to_owned).collect();
    out.push(format!("--arch={ffmpeg_arch}"));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_flags_are_lgpl_only_and_namespaced() {
        for must in [
            "--disable-gpl",
            "--disable-nonfree",
            "--disable-programs",
            "--disable-network",
            "--disable-doc",
            "--enable-shared",
            "--build-suffix=-reframe",
        ] {
            assert!(COMMON.contains(&must), "{must}");
        }
        assert!(
            !COMMON
                .iter()
                .any(|f| *f == "--enable-gpl" || *f == "--enable-nonfree")
        );
    }

    #[test]
    fn each_platform_has_its_hardware_api() {
        let has = |t: &str, f: &str| platform_flags(t).unwrap().iter().any(|x| x == f);
        assert!(has("aarch64-apple-darwin", "--enable-videotoolbox"));
        assert!(has("aarch64-apple-darwin", "--enable-audiotoolbox"));
        assert!(has("x86_64-apple-darwin", "--arch=x86_64"));
        assert!(has("aarch64-apple-ios", "--enable-videotoolbox"));
        assert!(has("aarch64-apple-ios", "--enable-cross-compile"));
        assert!(has("x86_64-pc-windows-msvc", "--enable-d3d11va"));
        assert!(has("x86_64-pc-windows-gnu", "--enable-mediafoundation"));
        assert!(has("x86_64-unknown-linux-gnu", "--enable-vaapi"));
        assert!(has("aarch64-linux-android", "--enable-mediacodec"));
        assert!(has("aarch64-linux-android", "--target-os=android"));
    }

    #[test]
    fn no_platform_enables_gpl() {
        for t in [
            "aarch64-apple-darwin",
            "aarch64-apple-ios",
            "x86_64-pc-windows-msvc",
            "x86_64-unknown-linux-gnu",
            "aarch64-linux-android",
        ] {
            assert!(
                !platform_flags(t)
                    .unwrap()
                    .iter()
                    .any(|f| f.contains("gpl") || f.contains("nonfree"))
            );
        }
    }

    #[test]
    fn unknown_targets_are_refused() {
        assert!(matches!(
            platform_flags("wasm32-unknown-unknown"),
            Err(XtaskError::UnsupportedTarget(_))
        ));
        assert!(matches!(
            platform_flags("riscv64-unknown-linux-gnu"),
            Err(XtaskError::UnsupportedTarget(_))
        ));
        assert!(matches!(
            platform_flags("aarch64-unknown-freebsd"),
            Err(XtaskError::UnsupportedTarget(_))
        ));
        assert_eq!(os_of("aarch64-apple-ios-sim").unwrap(), Os::Ios);
    }
}
