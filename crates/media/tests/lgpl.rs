#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use reframe_media::{
    BuildInfo, MediaError, assert_lgpl_build, build_info, check_lgpl, codec_available,
};

fn info(license: &str, configuration: &str) -> BuildInfo {
    BuildInfo {
        version: "9.1".into(),
        license: license.into(),
        configuration: configuration.into(),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn linked_ffmpeg_libraries_use_the_vendored_suffix() {
    use std::process::Command;

    let executable = std::env::current_exe().unwrap();
    let output = if cfg!(target_os = "macos") {
        Command::new("otool").args(["-L"]).arg(&executable).output()
    } else {
        Command::new("ldd").arg(&executable).output()
    }
    .unwrap_or_else(|error| panic!("could not inspect linked libraries: {error}"));
    assert!(output.status.success(), "library inspection failed");
    let listing = String::from_utf8(output.stdout).unwrap();
    let ffmpeg: Vec<_> = listing
        .lines()
        .filter(|line| line.contains("libav"))
        .collect();
    assert!(
        !ffmpeg.is_empty(),
        "no linked libav libraries found:\n{listing}"
    );
    for line in ffmpeg {
        assert!(
            line.contains("-reframe"),
            "FFmpeg dependency lacks the -reframe suffix: {line}"
        );
        assert!(
            !line.contains("/opt/homebrew/opt/ffmpeg"),
            "linked a Homebrew FFmpeg library: {line}"
        );
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[test]
fn linked_ffmpeg_library_name_check_is_skipped() {
    println!(
        "SKIP: linked FFmpeg library-name inspection is supported only on macOS and Linux ({}).",
        std::env::consts::OS
    );
}
#[test]
fn the_linked_ffmpeg_is_lgpl_only() {
    assert_lgpl_build().expect("the vendored FFmpeg must be LGPL-only");
    let build = build_info();
    assert!(build.license.starts_with("LGPL"), "{}", build.license);
    for flag in [
        "--disable-gpl",
        "--disable-nonfree",
        "--disable-network",
        "--disable-programs",
    ] {
        assert!(
            build.configuration.contains(flag),
            "configuration lacks {flag}: {}",
            build.configuration
        );
    }
    for banned in [
        "--enable-gpl",
        "--enable-nonfree",
        "--enable-version3",
        "libx264",
        "libx265",
        "libfdk",
    ] {
        assert!(
            !build.configuration.contains(banned),
            "configuration contains {banned}"
        );
    }
    assert!(!build.version.is_empty());
}

#[test]
fn gpl_encoders_are_absent() {
    for name in ["libx264", "libx265", "libx264rgb", "libfdk_aac", "libxvid"] {
        assert!(!codec_available(name, true), "{name} must not be linked");
    }
    for name in [
        "libopenh264",
        "libaom-av1",
        "libvpx-vp9",
        "libopus",
        "libmp3lame",
        "aac",
        "flac",
        "ffv1",
    ] {
        assert!(
            codec_available(name, true),
            "{name} encoder is part of the pinned build"
        );
    }
    assert!(!codec_available("no\0name", true));
}

#[test]
fn gpl_and_nonfree_flags_fail_the_check() {
    let clean = "--disable-gpl --disable-nonfree --enable-shared --enable-libopus";
    assert!(check_lgpl(&info("LGPL version 2.1 or later", clean)).is_ok());
    for bad in [
        "--enable-gpl",
        "--enable-nonfree",
        "--enable-version3",
        "--enable-libx264",
        "--enable-libx265",
        "--enable-libfdk-aac",
    ] {
        let configuration = format!("{clean} {bad}");
        let error = check_lgpl(&info("LGPL version 2.1 or later", &configuration)).unwrap_err();
        assert!(matches!(error, MediaError::NotLgpl(_)), "{bad}: {error}");
    }
    for license in [
        "GPL version 2 or later",
        "nonfree and unredistributable",
        "",
    ] {
        assert!(
            matches!(
                check_lgpl(&info(license, clean)),
                Err(MediaError::NotLgpl(_))
            ),
            "{license}"
        );
    }
}
