# Mobile Build

> **Status: Android (emulator) and iOS (simulator) build and pass `--selftest`; verified 2026-11-28 on macOS 26 arm64.** Everything below marked PASS was produced by the named script on that machine. Anything not in the table was not run. Related: [Qt Shell](./qt-shell.md#mobile), [Dependencies](./dependencies.md), [Security](./security.md).

## What was built

`crates/app` (cxx-qt 0.10.0, pinned) is the Qt Quick shell. `crates/mobile` (`reframe-mobile`) is a thin crate that makes it loadable on mobile:

- **Android**: `cdylib` exporting `main(argc, argv)`. `surf.reframe.ReframeActivity` (a `QtActivity` subclass that also hosts the Import pickers) `dlopen`s `libreframe_mobile_arm64-v8a.so` and calls it.
- **iOS**: `staticlib` exporting `reframe_ios_main(argc, argv)`, called from `ios/main.mm` (the Xcode-built executable's own `main`).
- Both call `reframe_app::run_with_args(argv)`. The new `run_with_args` exists because `cxx-qt-lib`'s `QGuiApplication::new()` reads `std::env::args_os()`, which is **empty** in a `dlopen`ed Android library (logcat showed `argv=[…so, --selftest]` but `std_args=[]`). `crates/app/src/app_args.rs` binds the same C++ constructor function with explicit arguments. This is upstreamable to cxx-qt-lib as `QGuiApplication::with_args`. No `[patch]` on any crate is used.
- On desktop targets `reframe-mobile` exports nothing.

## Versions

| Item | Version | Notes |
|------|---------|-------|
| Qt | **6.9.3** (macOS `clang_64`, `android_arm64_v8a`, `ios`) | installed by `scripts/install-qt.sh` with `aqtinstall` 3.3.0 into `~/Qt` (outside the repo); only `qtshadertools` (LGPL) added. cxx-qt issue #1250 reported 6.9.3 working on iOS, 6.10.1 not; 6.10+ not tried |
| Android NDK | 27.1.12297006 (r27b) | Qt 6.9 documents r27c; r27b worked. API level 28 (Qt 6.9's minimum) |
| Android SDK | platform android-36, build-tools 36.0.0 (35.0.0 present), JDK 17 | Gradle and AGP are downloaded by `androiddeployqt` on first run (dev-time network) |
| Target API, memory pages | API 36; every 64-bit library aligned to 16 KB | Google Play asks for both ([#292](https://github.com/skepjandi/reframe/issues/292)). The linker of NDK 27 aligns to 4 KB unless told otherwise: `scripts/android-build.sh` tells it for our library, `crates/xtask/src/platform.rs` for FFmpeg. `scripts/check-android-pages.sh` checks the finished package |
| Xcode | 26.5, iOS SDK 26.5; deployment target iOS 16.0 | |
| Rust | stable, targets `aarch64-linux-android`, `x86_64-apple-ios` for the apps | |
| cmake | system | iOS link step only |

Why no Android x86_64 / emulator ABI: the development machine is Apple silicon, its AVD (`Medium_Phone`) is arm64-v8a, so only arm64 was built. `x86_64-linux-android` is **cargo-checked** for the Qt-free crates but no Qt x86_64 Android kit is installed and no x86_64 app was built.

## Commands

The Android scripts run on macOS and on Linux x86_64 (the nightly workflow uses Linux); iOS needs macOS.

```sh
scripts/install-qt.sh                 # ~6 min for all three kits (iOS alone took 332 s); `android` leaves iOS out
scripts/android-build.sh              # cargo -> libreframe_mobile.so -> androiddeployqt/Gradle -> debug APK
scripts/android-run-selftest.sh       # install, launch with --selftest, assert from logcat
scripts/ios-build.sh                  # cargo staticlib -> CMake (Xcode generator) -> xcodebuild -> Reframe.app
scripts/ios-run-selftest.sh           # install on an iOS 18 simulator, launch with --selftest, assert from the log
scripts/check-targets.sh              # cargo check of the Qt-free crates on every installed target
scripts/package-macos.sh              # macdeployqt bundle, GPL plug-in removal, licence scan, bundle selftest
scripts/check-qt-licenses.sh <dir|apk> # fails on any GPL-only Qt module name; scripts/tests/test-check-qt-licenses.sh tests it
```

The shared FFmpeg build uses the `-reframe` library suffix (for example, `libavcodec-reframe.so`) on mobile targets too, to keep its libraries distinct from system FFmpeg libraries.

## Verified

| Check | Target | Result | Evidence |
|-------|--------|--------|----------|
| Debug APK builds (55 MB), licence scan clean | Android arm64-v8a | **PASS** | `android-build.sh`: cold 5 m 17 s (includes the Gradle/AGP download), warm 20-50 s |
| Install and `--selftest` on the emulator | `Medium_Phone` AVD (Android 17 image, arm64-v8a, 16 KB pages, headless, SwiftShader) | **PASS**, with an open fault (see [exit-time fault](#android-exit-time-fault)) | `android-run-selftest.sh`: app exits by itself in about 10 s; any `Fatal signal` or `FATAL EXCEPTION` in the app's process, or a QML error, fails the run, including after the PASS marker. Control: launched **without** the argument the process stays alive (pid present after 12 s), which the script reports as FAIL |
| Editor session with an export per codec preset | same emulator | **PASS** | `E2E_FIXTURE=<h264 mp4> scripts/android-run-selftest.sh`: import, edit and export as MP4/H.264, WebM/VP9, WebM/AV1, MP3 and Ogg/Opus; each output probed with `ffprobe` (codec names h264, vp9, av1, mp3, opus). Needed the app's `--e2e-preset` option and the `qsvg` plug-in |
| `.app` builds (106 MB debug), licence scan clean | iOS simulator x86_64 | **PASS** | `ios-build.sh`: about 2 m 45 s to 4 m with a cold Rust build |
| Install and `--selftest` on the simulator | iPhone 16, **iOS 18.6** simulator, x86_64 under Rosetta | **PASS** | `ios-run-selftest.sh`: exit code 0, no `qml:`/`Error`/`could not load` in the console output, about 28 s including simulator boot. The script printed FAIL on the earlier build where the `QtQuick` static plug-in was missing (`module "QtQuick" plugin "qtquick2plugin" not found`), so the assertion does detect a broken QML load |
| Cross `cargo check --all-targets` of the Qt-free crates (`core`, `frame`, `cli`, `engine`, `fx`, `audio`, `xtask`) | 11 targets: aarch64/x86_64 macOS, aarch64/sim/x86_64 iOS, aarch64/armv7/i686/x86_64 Android, x86_64 Linux gnu, x86_64 Windows msvc | **PASS** (all 11) | `check-targets.sh`, 4 m 55 s |
| `check-qt-licenses.sh` seeded-violation tests | host | **PASS** | `scripts/tests/test-check-qt-licenses.sh` (seeded Quick3D, Graphs, QmlCompiler, Waylandcompositor, CanvasPainter names in dirs and APKs fail; clean ones pass; `--delete` mode) |
| macOS bundle (`package-macos.sh`) | macOS arm64, Qt 6.9.3 kit | **PASS** (see [macOS bundle](#macos-bundle)) | `package-macos.sh`: 139 MB `dist/Reframe.app`, 3 m 30 s warm / 8 m cold |

### macOS bundle

`scripts/package-macos.sh` with the Qt 6.9.3 macOS kit: release build, `macdeployqt`, GPL-only plug-in removal and licence scan (OK), ad-hoc `codesign --verify --deep --strict`, relocation check (no Mach-O references `~/Qt`, Homebrew), then `--selftest` of the bundled binary in a scrubbed environment: exit 0, no QML warnings. Three fixes were needed on this machine, all in the script:

- Qt 6.9.3 headers need `-include arm_acle.h` under Xcode 26 clang (`__yield`), and `MACOSX_DEPLOYMENT_TARGET=12.0` (cc-rs otherwise targets macOS 26.5).
- `macdeployqt` copies the SQL driver plug-ins whose ODBC/PostgreSQL libraries are outside the bundle (`ERROR: no file at …`, and the relocation check failed on `libqsqlodbc.dylib`); the shell uses no Qt SQL, so `PlugIns/sqldrivers` is deleted.
- `macdeployqt` ships only the `cocoa` platform plug-in, so the bundle selftest runs on the real platform (needs a logged-in GUI session) instead of `offscreen`.
- With Homebrew's Qt, `macdeployqt` also leaves out the `QtQuick/Templates` `qmldir` and `plugins.qmltypes` (the bundle then fails with `module "QtQuick.Templates" is not installed`), and it skips the SVG image plug-in because nothing links QtSvg (every icon is an SVG). The script copies the metadata, adds `imageformats/libqsvg.dylib` through `macdeployqt -executable`, and copies `assets/packs` to `Contents/Resources`, where `bundled.rs` looks for it. Found by running the bundle in a macOS 27 VM.

Not covered: Developer ID signing and notarisation (the owner's Apple credentials).

## iOS simulator FFmpeg

`reframe-app` links `reframe-media`, so the iOS app needs the pinned LGPL FFmpeg for the target. `cargo xtask ffmpeg --target x86_64-apple-ios` cross-builds it (Xcode clang, simulator SDK, `-mios-simulator-version-min=16.0`, nasm for x86 asm) as **shared** libraries with the `-reframe` suffix, codec libraries (opus, lame, libvpx, libaom, openh264) folded in as static PIC archives, about 12 minutes. iOS does not support standalone third-party `.dylib` files in an app, only frameworks (Apple, "Placing content in a bundle"), so the same command then rewrites each library's install name to `@rpath/<name>.framework/<name>` (and the dependencies between them) and assembles `vendor/ffmpeg/<target>/Frameworks/<name>.framework/{<name>,Info.plist}`. `ios/CMakeLists.txt` links the `lib/` dylibs and has Xcode embed those seven frameworks (`XCODE_EMBED_FRAMEWORKS`, signed on copy), and `scripts/check-ffmpeg-bundle.sh` fails the build unless the frameworks and their `Info.plist` are present, no `.dylib` file is left in the bundle, everything is referenced through `@rpath`, the `LC_RPATH` is only `@executable_path/Frameworks`, and nothing points at Homebrew. FFmpeg stays shared-linked and LGPL (invariant 7). `rusty_ffmpeg` is cross-built with `FFMPEG_PKG_CONFIG_PATH`, `PKG_CONFIG_ALLOW_CROSS=1`, `FFMPEG_LINK_MODE=dynamic` and a simulator `-isysroot` for bindgen; these are exported by `ios-build.sh` only, so the macOS build is unchanged. Qt itself is still static on iOS, so the simulator app is a **development build, not a distributable one** (see the licensing decision above). `aarch64-apple-ios` is built and its frameworks verified (device archive); `aarch64-apple-ios-sim` configures but has not been built, and the existing `x86_64-apple-ios` prefix needs `cargo xtask ffmpeg --target x86_64-apple-ios` run again to gain its `Frameworks/` directory.

`ios-run-selftest.sh` loads `main.qml` in the simulator. Setting `E2E_FIXTURE=<h264 mp4>` also runs the editor session there; that phase is not verified for this phone-layout fix because the simulator FFmpeg prerequisite could not be fetched.

## Not verified

- **Editor session in the iOS simulator** (`E2E_FIXTURE=… scripts/ios-run-selftest.sh`): not verified for this fix. The `x86_64-apple-ios` FFmpeg build was attempted, but its initial `opus-1.6.1.tar.gz` download stalled at 3.3 MB; `scripts/ios-build.sh` and the simulator editor run were therefore not reached. The full editing session passes in the host offscreen phone layout at 393 px.
- **iOS device** builds: `scripts/release.sh ios` archives and exports a signed `.ipa` (see [Store Release](./store-release.md#ios-ipa)); not run on a device. iOS **App Store** distribution stays blocked by the licensing decision in [Qt Shell](./qt-shell.md#the-ios-problem). The simulator build links Qt statically, which is exactly the LGPL concern described there; it is a development build only.
- **arm64 iOS simulator**: impossible with Qt's official kit (see below), so only x86_64 on an iOS 18 runtime. iOS 26 simulators are arm64-only and refused the app (`Failed to find matching arch for input file`).
- **Android on a physical device or x86_64 emulator**; the release `.aab` is built and signed by `scripts/release.sh android` ([Store Release](./store-release.md#android-aab)). The emulator runs the debug APK, not the signed bundle. Play Store rules.
- **Windows and Linux**: `scripts/build-windows.ps1` and `scripts/build-linux.sh` are outlines marked UNVERIFIED in their headers; they were never run. Cross `cargo check` of the Qt-free crates for both targets passes, nothing more is claimed. Windows packaging (`windeployqt`, WiX/MSIX, Authenticode) and Linux packaging (`linuxdeploy` AppImage, Flatpak) are documented in the scripts' headers only.
- Touch input, gestures, GPU rendering on real hardware, performance, memory: the selftest proves only that `main.qml` loads and quits.
- Qt versions other than 6.9.3 on mobile.

### Android exit-time fault

**Open, not root-caused.** After the app has finished and quit, the process very occasionally logs `Fatal signal 11 (SIGSEGV), code 1 (SEGV_MAPERR), fault addr 0x0 in tid … (Jit thread pool), pid … (surf.reframe)` on the Android 17 emulator. Measured 2026-11-30 on `Medium_Phone` with the plain `--selftest` launch: 3 of the first 32 runs (two of them on the first attempts after an install) and 1 of 40 later runs. What the logs show in the captured reproduction:

- the app printed `main() returned 0` and, in the e2e mode, `UITEST E2E PASS`, about a second before the fault;
- `crash_dump64` then failed (`failed to open /proc/<tid>: No such file or directory`, `unexpected dump type`), so there is **no tombstone, no backtrace and no dropbox entry**: the process was already gone;
- Zygote logged `Process <pid> exited cleanly (0)`, so the process exit status was 0 and the signal did not kill it.

That is the signature of a race while the process exits. The faulting thread is named `Jit thread pool` (a name ART gives its JIT compiler threads), but a thread name does not say whose code the fault is in, and **it has not been established whether ART or reframe's native code (Qt, FFmpeg, the Rust shell) is responsible.** An attempt to separate the two by AOT-compiling the app (`cmd package compile -f -m speed`) was inconclusive: the fault is too rare to compare without hundreds of runs. No user-visible crash, no tombstone and exit status 0 were observed, but nothing here shows that Play's crash reporting would not count it. Because of that, `android-run-selftest.sh` does **not** filter it: a run that hits it fails and prints the log lines around it, and the e2e mode fails on a fault after its PASS marker. The first strict run after this was written (`scripts/android-run-selftest.sh` with `E2E_FIXTURE`, six launches) passed with no fault. To investigate: reproduce on a physical device and on another emulator image, and on a build that does not link FFmpeg, and capture a backtrace with `debuggerd`/`logcat -b crash` before the exit completes.

## Workarounds (each one is needed, none patches a dependency)

1. **Android library names.** Qt for Android names its libraries `libQt6Core_arm64-v8a.so`, but `cxx-qt-build` emits `-lQt6Core`. `android-build.sh` creates a directory of unsuffixed symlinks (`target/qtshim-android-arm64-v8a`) and passes `-L` through `CARGO_ENCODED_RUSTFLAGS`; it then asserts the final `.so` has no unsuffixed `NEEDED` entry (the real SONAMEs are kept) and exports `main`. Upstream fix: `qt-build-utils` should link the ABI-suffixed names for Android.
2. **Cross linkers.** `.cargo/config.toml` points `aarch64-linux-android`/`x86_64-linux-android` at `…28-clang`; the NDK `bin` is put on `PATH` by the script. iOS needs none.
3. **Qt's loader arguments.** `--es applicationArguments --selftest` on `am start` arrives as `argv[1]` of `main` (verified in logcat). Rust's `std::env::args()` is empty there, hence `run_with_args` above.
4. **iOS `__yield`.** Qt 6.9's `qyieldcpu.h` calls `__yield()` without `<arm_acle.h>`, which Xcode 26 clang rejects (`implicitly declaring library function '__yield'`). The script exports `CXXFLAGS_<target>="-include arm_acle.h"` for arm64 (device) builds. It was needed for the first aarch64 simulator attempt and is kept for device; it is not needed for x86_64 and is unverified on a device.
5. **iOS simulator architecture.** Qt's iOS kit's fat libraries and plug-in objects are `x86_64` (iOS Simulator platform) and `arm64` (iOS platform only). Linking an arm64 simulator app fails with `building for 'iOS-simulator', but linking in object file (…QGifPlugin_init.cpp.o) built for 'iOS'`. So the simulator app is x86_64 and runs only on iOS 18-or-earlier simulators (Rosetta). `ios-run-selftest.sh` creates the `Reframe-x86_64` iPhone 16 on the iOS 18.x runtime. Building Qt for arm64 simulator from source would remove this; not attempted.
6. **iOS compilers.** `cc-rs` must use Xcode's clang: an NDK `clang++` on `PATH` cannot parse the iOS 26 SDK's libc++ (`__builtin_ctzg`). The script sets `CC_x86_64_apple_ios`/`CXX_…` from `xcrun -f`.
7. **iOS static plug-ins.** Qt for iOS is static, so Cargo alone cannot link the platform plug-in (`QIOSIntegrationPlugin`) or the QML plug-ins (`qtquick2plugin`, Controls, Templates, Layouts…). `ios/CMakeLists.txt` uses `qt_import_plugins` and `qt_import_qml_plugins`; the QML scanner must be pointed at `crates/app/qml` with the target property `QT_QML_IMPORT_SCANNER_EXTRA_ROOT_PATHS` (`QT_QML_ROOT_PATH` alone finds nothing), found by inspecting `.qt/qml_imports/Reframe_conf.cmake` (0 imports → 30 imports). The Rust archive is force-loaded (`-Wl,-force_load`) so cxx-qt's initialisers and the compiled-in QML resources are kept.
8. **Staticlib only on iOS.** `cargo rustc -p reframe-mobile --lib --crate-type staticlib` because the manifest also declares `cdylib`, which cannot link without Qt on iOS. cxx-qt's `.prl` warnings on iOS framework paths (`Could not open …QtCore.prl`) are harmless here: CMake does the link.
9. **Manifest.** `android/package/AndroidManifest.xml` is Qt's template with INTERNET as the only permission (for the AI provider a user sets up) and with backups off. XML comments must not contain `--` (androiddeployqt's marker syntax made an early comment invalid).
10. **Static style set on iOS.** The scanner pulls every Quick Controls style plug-in (the `.app` is 106 MB in debug); only Basic is used at runtime. Trimming is future work.

## Cargo-only or CMake

- **Android: Cargo-only works.** Cargo builds the `cdylib` against Qt for Android's `qmake`; `androiddeployqt` (given a generated `deployment-settings.json`) wraps it with Qt's jars into the Gradle project. No CMake and no Qt Creator were needed.
- **iOS: Cargo for Rust and cxx-qt, CMake for the final link.** Cargo-only cannot work in practice because of static plug-in registration. `cxx_qt_import_crate` was not tried; the hand-rolled CMake project (a single `main.mm` plus `qt_import_*`) is small and works.
- **Recommendation:** keep Cargo as the one build driver for the Rust code on every platform; do not move the repo to a CMake superbuild. Treat `ios/` as the only CMake file. Revisit if iOS needs resources (asset catalogue, launch screen, entitlements) beyond what Qt's `qt_add_executable` generates, at which point `cxx_qt_import_crate` plus a full Xcode project is the likely next step.

## Licence guard

`scripts/check-qt-licenses.sh` scans an `.apk`, a directory or a bundle for the GPL-only module names from [Qt Shell](./qt-shell.md#licensing) and fails (exit 1) on any hit; `--delete` removes them from directory bundles first (used by `package-macos.sh`). Both mobile build scripts run it on their output; the APK and `.app` passed. Note the iOS `.app` links Qt statically (see the licensing section); the scan checks module names only, not licence obligations.

## Timings (this machine: 10 cores shared, `CARGO_BUILD_JOBS=3`)

| Step | Time |
|------|------|
| aqtinstall iOS kit | 332 s |
| Android build, cold | 5 m 17 s (Gradle/AGP download dominates) |
| Android build, warm | 20-50 s |
| Android selftest on a booted emulator | about 10 s |
| iOS build, cold Rust | about 4 m |
| iOS build, warm Rust | about 1-3 m |
| iOS selftest including simulator boot | about 28 s |
