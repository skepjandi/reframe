//! FFmpeg `configure` switches per target, and the cross toolchain for the targets `cargo xtask`
//! can build from a macOS host (the iOS triples; the required one is `x86_64-apple-ios`, the
//! architecture of Qt's iOS kit for the simulator). The other rows are the documented,
//! unexecuted starting point for each platform's build.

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
            "--pkg-config-flags=--static",
        ],
        Os::Linux => vec!["--enable-vaapi", "--pkg-config-flags=--static"],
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

/// Targets `cargo xtask ffmpeg --target <t>` can cross-build: from a macOS host the iOS triples
/// with Xcode (`x86_64-apple-ios` is the required one, the Qt 6.9 iOS kit has no arm64 simulator
/// slice; the arm64 ones cost nothing extra to configure), and from macOS or Linux Android arm64
/// with the NDK.
pub const CROSS_TARGETS: &[&str] = &[
    "x86_64-apple-ios",
    "aarch64-apple-ios-sim",
    "aarch64-apple-ios",
    ANDROID_TARGET,
];

/// The one Android ABI the app ships (`arm64-v8a`).
pub const ANDROID_TARGET: &str = "aarch64-linux-android";

/// Qt 6.9's minimum Android API level; the NDK compiler wrappers are named after it.
pub const ANDROID_API_LEVEL: u32 = 28;

/// The minimum iOS version every cross build targets, matching `scripts/ios-build.sh` and the
/// Xcode deployment target of the app.
pub const IOS_DEPLOYMENT_TARGET: &str = "16.0";

pub fn is_supported_cross_target(triple: &str) -> bool {
    CROSS_TARGETS.contains(&triple)
}

/// The Xcode SDK a triple builds against: the simulator triples use `iphonesimulator`, the
/// device triple `iphoneos`.
pub fn sdk_name(triple: &str) -> Result<&'static str, XtaskError> {
    match triple {
        "x86_64-apple-ios" | "aarch64-apple-ios-sim" => Ok("iphonesimulator"),
        "aarch64-apple-ios" => Ok("iphoneos"),
        _ => Err(XtaskError::UnsupportedTarget(triple.to_owned())),
    }
}

/// The `CFBundleSupportedPlatforms` value for an iOS triple: `iPhoneSimulator` or `iPhoneOS`.
pub fn ios_platform_name(triple: &str) -> Result<&'static str, XtaskError> {
    match sdk_name(triple)? {
        "iphonesimulator" => Ok("iPhoneSimulator"),
        _ => Ok("iPhoneOS"),
    }
}

/// The cross toolchain for one target: the C compiler command (with its arch, deployment
/// target and sysroot flags) and the per-build system additions each pinned library needs.
/// For iOS `clang` is Xcode's (`xcrun -f clang`) and `sdk` the `xcrun --sdk <name>
/// --show-sdk-path` result; for Android `clang` is the NDK's `aarch64-linux-android28-clang`
/// wrapper and `sdk` the NDK root. The caller supplies them so this stays a pure function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossSpec {
    /// Full `CC` value: the compiler plus, for Apple targets, `-arch`, the deployment-target flag
    /// and `-isysroot`.
    pub cc: String,
    /// The same for `CXX`.
    pub cxx: String,
    /// `--host` for autotools `configure` (run tests are skipped when it differs from the host).
    pub autotools_host: String,
    /// Extra CMake arguments that make it a cross build for the target SDK.
    pub cmake_args: Vec<String>,
    /// `--target` for libvpx's `configure` (its own target list names the platforms).
    pub vpx_target: String,
    /// `make` overrides for openh264's platform makefile.
    pub make_overrides: Vec<String>,
    /// The compiler and linker flags FFmpeg's `--extra-cflags`/`--extra-ldflags` need.
    pub cross_flags: String,
    /// FFmpeg `configure` switches naming the target's binutils (the host's cannot read ELF).
    pub configure_extra: Vec<String>,
    /// Environment for every library build (the NDK has `llvm-ar`, not `aarch64-linux-android-ar`).
    pub extra_env: Vec<(String, String)>,
}

/// Phones with memory pages of 16 KB load only libraries that are aligned to them, and Google Play asks for it.
/// The linker of NDK 27 aligns to 4 KB by itself.
const PAGES_16_KB: &str = "--extra-ldsoflags=-Wl,-z,max-page-size=16384";

fn android_cross_spec(clang: &str, ndk: &str) -> CrossSpec {
    let bin = std::path::Path::new(clang)
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    CrossSpec {
        cc: clang.to_owned(),
        cxx: format!("{clang}++"),
        autotools_host: "aarch64-linux-android".to_owned(),
        cmake_args: vec![
            format!("-DCMAKE_TOOLCHAIN_FILE={ndk}/build/cmake/android.toolchain.cmake"),
            "-DANDROID_ABI=arm64-v8a".to_owned(),
            format!("-DANDROID_PLATFORM=android-{ANDROID_API_LEVEL}"),
        ],
        vpx_target: "arm64-android-gcc".to_owned(),
        make_overrides: vec![
            "OS=android".to_owned(),
            "ARCH=arm64".to_owned(),
            format!("NDKROOT={ndk}"),
            format!("TARGET=android-{ANDROID_API_LEVEL}"),
        ],
        cross_flags: String::new(),
        // Bionic keeps libm separate; the static openh264 (C++) needs it in FFmpeg's link tests.
        configure_extra: ["ar", "nm", "ranlib", "strip"]
            .iter()
            .map(|tool| format!("--{tool}={bin}/llvm-{tool}"))
            .chain(["--extra-libs=-lm".to_owned(), PAGES_16_KB.to_owned()])
            .collect(),
        extra_env: [
            ("AR", "ar"),
            ("NM", "nm"),
            ("RANLIB", "ranlib"),
            ("STRIP", "strip"),
        ]
        .iter()
        .map(|(var, tool)| ((*var).to_owned(), format!("{bin}/llvm-{tool}")))
        .collect(),
    }
}

pub fn cross_spec(triple: &str, clang: &str, sdk: &str) -> Result<CrossSpec, XtaskError> {
    if !is_supported_cross_target(triple) {
        return Err(XtaskError::UnsupportedTarget(triple.to_owned()));
    }
    if triple == ANDROID_TARGET {
        return Ok(android_cross_spec(clang, sdk));
    }
    let (arch, min_flag) = match triple {
        "x86_64-apple-ios" => ("x86_64", "-mios-simulator-version-min"),
        "aarch64-apple-ios-sim" => ("arm64", "-mios-simulator-version-min"),
        "aarch64-apple-ios" => ("arm64", "-miphoneos-version-min"),
        _ => return Err(XtaskError::UnsupportedTarget(triple.to_owned())),
    };
    let vpx_target = match triple {
        "x86_64-apple-ios" => "x86_64-iphonesimulator-gcc",
        "aarch64-apple-ios-sim" => "arm64-darwin25-gcc",
        "aarch64-apple-ios" => "arm64-darwin-gcc",
        _ => return Err(XtaskError::UnsupportedTarget(triple.to_owned())),
    };
    let cross_flags = format!("-arch {arch} {min_flag}={IOS_DEPLOYMENT_TARGET} -isysroot {sdk}");
    let compiler = |exe: &str| {
        format!("{exe} -arch {arch} {min_flag}={IOS_DEPLOYMENT_TARGET} -isysroot {sdk}")
    };
    Ok(CrossSpec {
        cc: compiler(clang),
        cxx: compiler(&format!("{clang}++")),
        autotools_host: format!("{}-apple-darwin", triple.split('-').next().unwrap_or("")),
        cmake_args: [
            "-DCMAKE_SYSTEM_NAME=iOS".to_owned(),
            format!("-DCMAKE_OSX_SYSROOT={}", sdk_name(triple)?),
            format!("-DCMAKE_OSX_ARCHITECTURES={arch}"),
            format!("-DCMAKE_OSX_DEPLOYMENT_TARGET={IOS_DEPLOYMENT_TARGET}"),
            format!("-DCMAKE_C_COMPILER={clang}"),
            format!("-DCMAKE_CXX_COMPILER={clang}++"),
        ]
        .into_iter()
        .collect(),
        vpx_target: vpx_target.to_owned(),
        make_overrides: vec![
            "OS=ios".to_owned(),
            format!("ARCH={arch}"),
            format!("SDK_MIN={IOS_DEPLOYMENT_TARGET}"),
        ],
        cross_flags,
        configure_extra: Vec::new(),
        extra_env: Vec::new(),
    })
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
        assert!(!has("x86_64-unknown-linux-gnu", "--enable-nvenc"));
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

    #[test]
    fn every_cross_target_has_a_complete_toolchain_spec() {
        for triple in CROSS_TARGETS.iter().filter(|t| **t != ANDROID_TARGET) {
            let spec = cross_spec(triple, "/usr/bin/clang", "/sdk").unwrap();
            assert!(spec.cc.starts_with("/usr/bin/clang -arch "), "{triple}");
            assert!(spec.cc.contains("-isysroot /sdk"), "{triple}");
            assert!(
                spec.cmake_args
                    .contains(&"-DCMAKE_SYSTEM_NAME=iOS".to_owned()),
                "{triple}"
            );
            assert!(
                spec.make_overrides.contains(&"OS=ios".to_owned()),
                "{triple}"
            );
            assert_eq!(
                spec.autotools_host,
                format!("{}-apple-darwin", triple.split('-').next().unwrap_or("")),
                "{triple}"
            );
        }
    }

    #[test]
    fn simulator_and_device_targets_pick_their_sdk() {
        assert_eq!(sdk_name("x86_64-apple-ios").unwrap(), "iphonesimulator");
        assert_eq!(
            sdk_name("aarch64-apple-ios-sim").unwrap(),
            "iphonesimulator"
        );
        assert_eq!(sdk_name("aarch64-apple-ios").unwrap(), "iphoneos");
        assert!(sdk_name("aarch64-linux-android").is_err());
        assert_eq!(
            ios_platform_name("x86_64-apple-ios").unwrap(),
            "iPhoneSimulator"
        );
        assert_eq!(ios_platform_name("aarch64-apple-ios").unwrap(), "iPhoneOS");
    }

    #[test]
    fn the_required_simulator_target_has_each_recipe() {
        let spec = cross_spec("x86_64-apple-ios", "clang", "/sdk").unwrap();
        assert_eq!(spec.vpx_target, "x86_64-iphonesimulator-gcc");
        assert!(spec.make_overrides.contains(&"ARCH=x86_64".to_owned()));
        assert!(spec.cc.contains("-mios-simulator-version-min=16.0"));
        assert!(spec.cross_flags.contains("-arch x86_64"));
        assert!(
            cross_spec("aarch64-apple-ios", "clang", "/sdk")
                .unwrap()
                .cc
                .contains("-miphoneos-version-min=16.0")
        );
    }

    #[test]
    fn android_uses_the_ndk_compiler_and_binutils() {
        let spec = cross_spec(
            ANDROID_TARGET,
            "/ndk/bin/aarch64-linux-android28-clang",
            "/ndk",
        )
        .unwrap();
        assert_eq!(spec.cc, "/ndk/bin/aarch64-linux-android28-clang");
        assert_eq!(spec.cxx, "/ndk/bin/aarch64-linux-android28-clang++");
        assert!(
            spec.configure_extra
                .contains(&"--ar=/ndk/bin/llvm-ar".to_owned())
        );
        assert!(
            spec.configure_extra
                .contains(&"--strip=/ndk/bin/llvm-strip".to_owned())
        );
        assert!(
            spec.cmake_args
                .iter()
                .any(|a| a.ends_with("/ndk/build/cmake/android.toolchain.cmake"))
        );
        assert_eq!(spec.vpx_target, "arm64-android-gcc");
        assert!(spec.configure_extra.contains(&PAGES_16_KB.to_owned()));
    }

    #[test]
    fn unsupported_cross_targets_are_refused() {
        assert!(matches!(
            cross_spec("x86_64-linux-android", "clang", "/sdk"),
            Err(XtaskError::UnsupportedTarget(_))
        ));
        assert!(!is_supported_cross_target("x86_64-unknown-linux-gnu"));
    }
}
