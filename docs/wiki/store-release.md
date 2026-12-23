# Store Release

> **Status: all three packages build (2026-11-30, macOS 26 arm64, `scripts/release.sh`): `Reframe.aab` 42 MB, `Reframe.ipa` 29 MB, `Reframe.pkg` 66 MB, version 0.0.1 build 51.** Not run on any device, emulator or sandbox, and nothing was uploaded. Everything marked PASS below was produced by the named script on that machine. Related: [Mobile Build](./mobile-build.md), [Qt Shell](./qt-shell.md#the-ios-problem), [Security](./security.md).

## Identity

| Item | Value |
|------|-------|
| Apple bundle ID (iOS and macOS) | `surf.reframe` |
| Google Play package name | `surf.reframe` |
| Apple Team ID | not stored in the repo; pass it as `DEVELOPMENT_TEAM` |
| App Store Connect SKU | `reframe` (one record for iOS and macOS) |

Both IDs are permanent once published. They are set in `ios/CMakeLists.txt`, `android/package/AndroidManifest.xml` and `scripts/package-macos.sh`. The QML module URI `org.reframe.app` is internal and is not an app identity.

## Rules

- **Executables for macOS, iOS and Android are never attached to a GitHub Release** (`.app`, `.pkg`, `.dmg`, `.ipa`, `.aab`, `.apk`), and no GitHub Release is ever created for those platforms. They are distributed through the App Store, the Mac App Store and Google Play only. The repository ignores them. GitHub Releases carry the Windows and Linux builds only ([Desktop releases](#desktop-releases-github)).
- **Signing material is never committed**: certificates, `.p12`, provisioning profiles, keystores, API keys. They reach the scripts through the environment variables below.
- **The Apple App Store is blocked** until the iOS licensing decision is made ([roadmap risk 1](./roadmap.md#risks)). `scripts/release.sh ios` builds an `.ipa` locally; do not upload it to App Store Connect before the decision.
- Every shipped bundle passes `scripts/check-qt-licenses.sh` (file names, and the libraries each program links) and, on Apple platforms, `scripts/check-ffmpeg-bundle.sh` (invariants 7 and 11).

## Build everything: `scripts/release.sh`

```sh
export DEVELOPMENT_TEAM=<apple team id>
export REFRAME_KEYSTORE=<path to upload keystore> REFRAME_KEY_ALIAS=<alias> REFRAME_KEYSTORE_PASS=<password>
scripts/release.sh [macos] [ios] [android]        # default: all three
```

Output goes to the gitignored `releases/<version>-<build>/<platform>/`. `<version>` is `crates/app/Cargo.toml`'s version. **`<build>` is allocated on every run by `scripts/build-number.sh`**: `max(seconds since 2026-01-01 UTC, last allocated + 1)` (for example `28785593`), with the last allocated number kept in `$REFRAME_STATE_DIR/build-number` (default `~/.reframe`, outside every worktree) under a lock file created exclusively and a write-then-rename. Both stores reject a repeated or lower number (Play's `versionCode` must increase across all releases regardless of `versionName`). What this guarantees, for everything that shares one state directory on a filesystem with atomic exclusive create: two runs in the same second get different numbers; a clock that steps backwards cannot lower the number; concurrent runs from different worktrees never collide; a failed allocation stops the release. **The lock fails closed.** Only the process that created it ever removes it (on exit, or on INT, TERM or HUP); a lock that outlives its owner (SIGKILL, power loss) is **never taken over automatically**, because process ids mean nothing across hosts and two waiters cannot both safely steal one. The next run waits `REFRAME_LOCK_WAIT` seconds (default 30) and then stops, printing the owner recorded in the lock (`pid … on <host> since …`); a person removes `build-number.lock` after checking that no allocator is running on any host sharing the state directory. What it does **not** guarantee: machines or CI runners with separate state directories are not coordinated (they share only the clock as a seed), so for more than one build machine point `REFRAME_STATE_DIR` at one shared store or allocate from a single coordinator; a network filesystem whose `mkdir` is not atomic is unsupported; and a number is consumed even if the build then fails (gaps are fine). A clock before 2026-01-01 is refused, and the number must stay under Android's `versionCode` limit of 2,100,000,000 (about 2092 at the clock rate). `scripts/tests/test-build-number.sh` (49 assertions, repeated runs stable) covers same-second allocation, clock rollback, override validation, persistence, limits, 12 concurrent waiters against a dead-pid, live-pid and other-host lock (all fail closed, lock and owner record untouched, nothing allocated), 20 concurrent allocations after manual removal, a live holder with a waiting allocator, INT, TERM and HUP releasing the lock, SIGKILL leaving it, and 40 concurrent allocations. It becomes `CFBundleVersion` (iOS, macOS) and the Android `versionCode`; the version becomes `CFBundleShortVersionString` and `versionName`. The first Play upload fixes the floor, so a number must never be lowered afterwards.

```
releases/1.0.0-28785593/macos/Reframe.pkg
releases/1.0.0-28785593/ios/Reframe.ipa
releases/1.0.0-28785593/android/Reframe.aab
```

The script uploads nothing. Run it from a worktree (`AGENTS.md`); set `CARGO_TARGET_DIR` to a shared directory if disk is tight.

| Variable | Meaning |
|----------|---------|
| `DEVELOPMENT_TEAM` | Apple team ID (macos, ios) |
| `IOS_PROFILE_NAME`, `MAS_PROFILE_NAME` | Optional: names of the App Store profiles for `surf.reframe` installed from the developer portal; switches export to manual signing. Unset: automatic signing (needs Xcode signed into the developer account) |
| `ASC_KEY_PATH`, `ASC_KEY_ID`, `ASC_ISSUER_ID` | Optional: App Store Connect API key, so Xcode can create profiles without a signed-in account |
| `REFRAME_KEYSTORE`, `REFRAME_KEY_ALIAS`, `REFRAME_KEYSTORE_PASS` | Android upload keystore, its alias and password |
| `REFRAME_BUILD_NUMBER` | Deliberate override of the allocated build number: an integer strictly greater than the last allocated one (rejected otherwise), which becomes the new floor. A bare `BUILD_NUMBER` in the environment is **ignored**: a stale one in a shell once stamped a build with the wrong number |
| `REFRAME_STATE_DIR` | Where the allocator keeps its state (default `~/.reframe`); share it to coordinate several build machines |

Prerequisites: [Mobile Build](./mobile-build.md#versions) (Qt kits, NDK, JDK 17, Xcode), and the vendored FFmpeg for each target (`cargo xtask ffmpeg --target aarch64-apple-darwin`, `aarch64-apple-ios`, `aarch64-linux-android`).

## Android: `.aab`

**PASS** on 2026-11-30: `scripts/release.sh android` produced `releases/0.0.1-51/android/Reframe.aab`. It runs `PROFILE=release AAB=1 scripts/android-build.sh`:

1. Builds the vendored LGPL FFmpeg's pkg-config files into the Rust build (`FFMPEG_PKG_CONFIG_PATH`, dynamic) and `libreframe_mobile.so` for `aarch64-linux-android`.
2. Writes `deployment-settings.json` with the version name and code and the seven `lib*-reframe.so` FFmpeg libraries as `android-extra-libs`; Android resolves them by their unversioned SONAME next to the app library.
3. Runs `androiddeployqt --aab --release --sign <keystore> <alias>`, then `scripts/check-qt-licenses.sh` on the bundle.

Checked on the result: the bundle verifies with `jarsigner`, the package is `surf.reframe`, the seven FFmpeg libraries are in `base/lib/arm64-v8a`, and the merged manifest declares **no** INTERNET, ACCESS_NETWORK_STATE or WRITE_EXTERNAL_STORAGE permission. `androiddeployqt` adds those for the Qt modules it deploys unless the permissions marker is missing from `android/package/AndroidManifest.xml`, so the marker is left out on purpose.

The upload key is created once and kept outside the repository:

```sh
keytool -genkeypair -v -keystore "$REFRAME_KEYSTORE" -alias "$REFRAME_KEY_ALIAS" \
  -keyalg RSA -keysize 4096 -validity 10000
```

Back it up: Play registers it at the first upload. Only `arm64-v8a` is built. The Android FFmpeg carries all five external codec libraries (opus, lame, libvpx, libaom, openh264), so every export preset is available. **Emulator check (2026-11-30, `Medium_Phone` arm64):** `E2E_FIXTURE=<h264 mp4> scripts/android-run-selftest.sh` ran the editor session (import, edit, export) once per preset and probed each output: MP4/H.264, WebM/VP9, WebM/AV1, MP3 and Ogg/Opus all exported and decode as the expected codec, with no fatal signal in the app's process after any of the six launches. It runs the debug APK, not the signed `.aab`; not run on a physical device. The app also needs the `qsvg` image plug-in and `libQt6Svg` in the package (`android-extra-plugins`/`android-extra-libs`), otherwise every SVG icon fails to decode.

**Open fault:** on the Android 17 emulator, about 1 launch in 10 to 40 logs a SIGSEGV in a `Jit thread pool` thread of the app's process shortly after the app has quit; the process exit status is still 0 and no backtrace could be captured. It is **not root-caused and not filtered out of the selftest**; details and next steps in [Mobile Build](./mobile-build.md#android-exit-time-fault). Treat it as a release risk until reproduced on a physical device.

## iOS: `.ipa`

`scripts/release.sh ios` runs `TARGET=device ARCHIVE=1 scripts/ios-build.sh`:

1. `cargo rustc --release` for `aarch64-apple-ios`, then CMake (Xcode generator) with the Cargo version and `BUILD_NUMBER`.
2. `xcodebuild archive` (Release, `iphoneos`). The Xcode target embeds the seven FFmpeg **frameworks** (`libav*-reframe.framework`, assembled by `cargo xtask ffmpeg --target aarch64-apple-ios`; iOS does not support standalone third-party `.dylib` files) into `Frameworks/` as one of its own build steps (`XCODE_EMBED_FRAMEWORKS` with sign-on-copy), so they are signed together with the app. Nothing may modify the archive afterwards.
3. `xcodebuild -exportArchive` with `method` = `app-store-connect` to `ios/build/ipa/`, then `codesign --verify`, the licence scan and the FFmpeg bundle check on the unzipped app.

**PASS 2026-11-30:** all three steps. With Xcode signed into the developer account, automatic signing created the App Store profile `iOS Team Store Provisioning Profile: surf.reframe`. Build 51 shipped the FFmpeg libraries as seven bare `.dylib` files; **build 53 (`releases/0.0.1-53/ios/Reframe.ipa`) ships them as seven frameworks and was checked independently of the build script:** no `.dylib` file in the bundle, the executable links `@rpath/libav*-reframe.framework/libav*-reframe`, `LC_RPATH` is only `@executable_path/Frameworks` (build 51 also carried the absolute build path `…/vendor/ffmpeg/aarch64-apple-ios/lib`), `codesign --verify --deep --strict` succeeds, the frameworks are signed with the team identity (`surf.reframe.ffmpeg.<name>`), no Swift references, plus the licence scan and the extended FFmpeg bundle check. Whether Apple's validator now accepts it, including 90426, is **not verified**. Without a signed-in account, export stops with "No Accounts" / "No profiles for 'surf.reframe'": sign into Xcode, install an App Store profile and set `IOS_PROFILE_NAME`, or pass an App Store Connect API key. Not run on a device; blocked for store submission by the licensing decision.

The privacy manifest and the usage-description strings (photo library, microphone) must be present before App Review; none exist yet.

**Transporter 90426, "Invalid Swift Support: the SwiftSupport folder is missing" (owner-reported for build 51):** the app has no Swift (no `libswift*` load commands, `__swift*` sections or strings, and OpenMedia's accepted `.ipa` has no `SwiftSupport` folder either), but build 51's `Frameworks/` held seven standalone `.dylib` files, which Apple's bundle-structure documentation says iOS does not support (only Swift system libraries are exempt), so a validator treating them as Swift libraries is the leading explanation. `[INFERENCE]` The libraries are now frameworks (build 53). If 90426 persists the exact validator output is needed (Transporter's "Log…" or `altool --validate-app`). 90725 (future-SDK deadline) is a warning, as for OpenMedia's identical Xcode 26.5. The executable also links `/System/Library/Frameworks/IOKit.framework/Versions/A/IOKit`; no Rust dependency in `Cargo.lock` provides it, so `[INFERENCE]` it comes from Qt's static iOS libraries, which Qt apps on the App Store also link.

## macOS: `.pkg` for the Mac App Store

`scripts/release.sh macos`:

1. `scripts/package-macos.sh` builds `dist/Reframe.app` (release, `macdeployqt`, GPL plug-in removal, licence scan, relocation check, bundle `--selftest`). **PASS** 2026-11-30: 185 MB, selftest exit 0.
2. Signs the app ad hoc with the App Sandbox entitlements (user-selected read-write files only; no network), wraps it in a minimal `.xcarchive`, and runs `xcodebuild -exportArchive` with `method` = `app-store-connect`. Xcode adds the application and team identifiers from the profile and re-signs everything with the distribution certificate and the installer certificate.
3. Copies the `.pkg` to `releases/<version>-<build>/macos/Reframe.pkg`.

**PASS 2026-11-30:** `releases/0.0.1-51/macos/Reframe.pkg` (66 MB) exported with automatic signing and is signed by `3rd Party Mac Developer Installer` for the team. `MAS_PROFILE_NAME` selects a manually installed profile instead. **Transporter rejected build 51 with ITMS-90255, "files only readable by the root user":** all 4,427 entries in the installer were mode 600/700, because the build shell's `umask` was 077. `release.sh` and `package-macos.sh` now set `umask 022`, `chmod -R u+rwX,go+rX` the bundle and clear extended attributes. **Rebuilt as `releases/0.0.1-52/macos/Reframe.pkg`; its Bom now records 644/755 for every entry (checked with `lsbom -p fm`).** Not re-delivered, so whether Apple accepts it is unverified. The package still contains 2,213 AppleDouble `._*` entries, because macOS adds a protected `com.apple.provenance` attribute to every file this build writes and `xattr -cr` cannot remove it; build 51 had them too and only the permission error was reported, so `[INFERENCE]` they are not blocking. **Not verified:** installing the `.pkg`, and the app running inside the App Sandbox (plug-in and FFmpeg dylib loading under sandbox are untested). `package-macos.sh` writes `LSApplicationCategoryType` and takes `CFBundleVersion` from `BUILD_NUMBER`. Usage-description strings are missing, as on iOS.

Upload (not done by any script): Transporter, or `xcrun altool --upload-app -f <file> -t ios|macos --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"`.

## Desktop releases (GitHub)

Windows and Linux are the only platforms published as GitHub Release files. `.github/workflows/release.yml` builds them on GitHub-hosted runners and publishes them when a tag `v<version>` is pushed (the tag must equal the workspace version in `Cargo.toml`); a pull request touching the packaging builds both packages as workflow artifacts without publishing.

| File | Built by | Contents |
|------|----------|----------|
| `Reframe-linux-x86_64.AppImage` | `scripts/package-linux.sh` (Ubuntu 22.04, Qt 6.9.3) | `linuxdeploy` and its Qt plug-in (pinned by SHA-256), the vendored LGPL FFmpeg, offscreen `--selftest` run from the AppDir before packing |
| `Reframe-windows-x86_64-setup.exe` | `scripts/package-windows.sh` (Inno Setup, `scripts/windows-installer.iss`) | Per-user installer with branded wizard art and the Reframe icon (no administrator prompt, `%LOCALAPPDATA%\Programs\Reframe`, desktop shortcut on by default, license page, uninstaller) of the same verified folder as the zip, including `reframe-package.txt`; installed silently and `--selftest` run from the install folder before upload |
| `Reframe-windows-x86_64.zip` | `scripts/package-windows.sh` (Windows Server 2022, MSVC, Qt 6.9.3) | `windeployqt`, the vendored LGPL FFmpeg DLLs built with MinGW-w64 under MSYS2 (UCRT64), `--selftest` run from the unpacked folder; the file the in-app updater downloads |
| `SHA256SUMS.txt` | the `publish` job | checksums of the three files |

The landing page (`reframe-landing`) links to these exact names through `releases/latest/download/`; do not rename them. Not done: Authenticode signing of the Windows build and installer (needs the owner's certificate; SmartScreen warns until then), Linux arm64, and any run of either package on a real machine.

**Licence texts.** Every package has a `licenses/` folder (Windows: in the app folder; AppImage: `usr/bin/licenses`; macOS: `Contents/Resources/licenses`; phones: compiled into the app). `cargo xtask licenses` writes it and nothing in it is kept by hand:

| What | Where the text comes from |
|---|---|
| Rust crates | `cargo metadata` for the package's target; each crate's own files. A crate without one gets the standard text of its licence (`crates/xtask/spdx`) with its name, authors and address on top. A licence that `deny.toml` does not allow stops the build |
| FFmpeg and its codecs | `license_files` in `vendor/ffmpeg.toml`, copied from the unpacked sources by `cargo xtask ffmpeg` |
| Qt, ICU | `crates/xtask/spdx` |
| Fonts, icons | the licence files beside them in the repository |
| Libraries from the build system | `licenses/system/<library>.txt`: the Debian copyright file on Linux, the MSYS2 package's licence on Windows |

`cargo xtask licenses --check <package>` then opens the finished folder and fails when a shared library has no text or a listed text is missing or empty. The packaging scripts run it before they pack. `licenses/README.txt` names the Qt and FFmpeg versions, links their exact sources and explains how to replace them.

The Windows zip carries `reframe-package.txt` (the version) next to `reframe-app.exe`; the in-app updater ([Update Crate](./update-crate.md)) rewrites only a folder that has it, so a development build is never replaced. The updater reads these same asset names and `SHA256SUMS.txt` from the latest release: renaming either breaks updating for every installed copy.

Release steps: bump the version (own PR), merge, then `git tag v<version> && git push origin v<version>` from `main`.

## Store listing checklist

- **Privacy**: both stores ask for a privacy declaration. reframe collects nothing; the one network use, a user-confirmed model download, is described in [Security](./security.md#network). The Android build declares no network permission, so that download cannot work there until the permission is added deliberately.
- **Export compliance (Apple)**: answer the encryption question yourself; the app implements no encryption of its own.
- **Play Data safety form**: "no data collected, no data shared".
- **Content rating, target audience, screenshots** are the owner's, and screenshots are never used as test evidence.
