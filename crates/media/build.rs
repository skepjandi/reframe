//! Refuses to build against any FFmpeg but our own. `rusty_ffmpeg` asks pkg-config, which quietly goes
//! on to the system's FFmpeg when ours is missing: another version, often under the GPL.

use std::path::Path;

fn main() {
    println!("cargo::rerun-if-env-changed=FFMPEG_PKG_CONFIG_PATH");
    // For Windows, `rusty_ffmpeg` takes the folders that FFMPEG_LIBS_DIR and FFMPEG_INCLUDE_DIR name and
    // never asks pkg-config; `.cargo/config.toml` sets this variable there all the same.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        return;
    }
    let Ok(folder) = std::env::var("FFMPEG_PKG_CONFIG_PATH") else {
        return;
    };
    let file = Path::new(&folder).join("libavcodec.pc");
    println!("cargo::rerun-if-changed={}", file.display());
    let ours = std::fs::read_to_string(&file).is_ok_and(|text| text.contains("-lavcodec-reframe"));
    if !ours {
        println!(
            "cargo::error=our FFmpeg is not at {folder}. Run `cargo xtask ffmpeg`, then `cargo clean -p rusty_ffmpeg`"
        );
    }
}
