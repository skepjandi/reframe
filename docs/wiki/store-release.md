# Store Release

> **Status: Design. Nothing on this page has been run, and only the macOS `.app` step is a runnable recipe.** The debug builds in [Mobile Build](./mobile-build.md) are verified. The iOS `.ipa` and Android `.aab` paths cannot be run yet: [Blockers](#blockers) lists the missing pieces, and those sections are the target procedure, not instructions to follow today. Related: [Mobile Build](./mobile-build.md), [Qt Shell](./qt-shell.md#the-ios-problem), [Security](./security.md).

## Identity

| Item | Value |
|------|-------|
| Apple bundle ID (iOS and macOS) | `surf.reframe` |
| Google Play package name | `surf.reframe` |
| Apple Team ID | not stored in the repo; pass it as `DEVELOPMENT_TEAM` |
| App Store Connect SKU | `reframe` (one record for iOS and macOS) |

Both IDs are permanent once published. They are set in `ios/CMakeLists.txt`, `android/package/AndroidManifest.xml` and `scripts/package-macos.sh`. The QML module URI `org.reframe.app` is internal and is not an app identity.

## Rules

- **Executables for macOS, iOS and Android are never attached to a GitHub Release** (`.app`, `.pkg`, `.dmg`, `.ipa`, `.aab`, `.apk`). They are distributed through the App Store, the Mac App Store and Google Play only. The repository ignores them.
- **Signing material is never committed**: certificates, `.p12`, provisioning profiles, keystores, API keys. Pass them by environment variable name (below). `.gitignore` already covers the file types.
- **The Apple App Store is blocked** until the iOS licensing decision is made ([roadmap risk 1](./roadmap.md#risks)). Building an `.ipa` for TestFlight or the store before that is not allowed.
- Every shipped bundle passes `scripts/check-qt-licenses.sh` and the FFmpeg checks (invariants 7 and 11).

## The `releases/` folder

`scripts/release.sh [macos] [android] [ios]` writes store packages to `releases/<version>-<build>/<platform>/`, a gitignored folder on the build machine (default platforms: macos and android). `<version>` is `crates/app/Cargo.toml`'s version; `<build>` is `BUILD_NUMBER`, by default the commit count of `HEAD`, and becomes `CFBundleVersion` and the Android `versionCode`.

```
releases/0.1.0-482/macos/Reframe-MacAppStore.pkg
releases/0.1.0-482/android/Reframe.aab
releases/0.1.0-482/ios/Reframe.ipa      # not implemented, see Blockers
```

The script uploads nothing. Signing inputs come from the [environment](#environment) (`MAS_PROFILE` is the path of the Mac App Store provisioning profile, and `DEVELOPMENT_TEAM` the team ID). The macOS and Android paths are written but UNVERIFIED; `ios` exits with the blocker list.

## Blockers

The `.ipa` cannot be built until the iOS blockers below are resolved; the macOS and Android packages are implemented in `scripts/release.sh` but unverified. Each blocker is code or configuration that must land and be verified.

| # | Blocker | Affects |
|---|---------|---------|
| 1 | **iOS licensing decision** ([roadmap risk 1](./roadmap.md#risks)). No iOS build goes to the store before it. | `.ipa` |
| 2 | **iOS release build.** `scripts/ios-build.sh` builds Debug for the simulator only; it has no Release device path, and the device branch is untested. | `.ipa` |
| 3 | **FFmpeg embedded and signed during the build.** `ios-build.sh` copies the seven `libav*-reframe` dylibs into `Frameworks/` after `xcodebuild`. For an archive that is too late: changing the bundle afterwards invalidates its code signature. The copy must be a build step of the Xcode target (CMake `POST_BUILD` or an embed phase) so Xcode signs the dylibs and the app together during `archive`. Then `scripts/check-ffmpeg-bundle.sh` runs on the exported app. | `.ipa` |
| 4 | **iOS version numbers.** `ios/CMakeLists.txt` hardcodes `MACOSX_BUNDLE_SHORT_VERSION_STRING 0.0.1` and `MACOSX_BUNDLE_BUNDLE_VERSION 1`; it must take the Cargo version and `BUILD_NUMBER`. (macOS and Android already do, via `release.sh`; unverified.) | `.ipa` |
| 5 | **Android release path unverified.** `android-build.sh` with `AAB=1` runs `androiddeployqt --aab --release --sign`; never run, since it needs the upload keystore. | `.aab` |
| 6 | **Mac App Store metadata unverified.** `package-macos.sh` now writes `LSApplicationCategoryType` and `release.sh` writes the sandbox entitlements and embeds the profile; no usage-description strings yet, and none of it has been run. | `.pkg` |
| 7 | **Privacy manifest and usage strings** for iOS and macOS (photo library, microphone). None exist. | `.ipa`, `.pkg` |
| 8 | **Mac App Store sandbox.** The dynamically linked Qt bundle has not been run inside the App Sandbox; plug-in and FFmpeg dylib loading under sandbox are untested. | `.pkg` |

## Environment

Set once per shell; none of these values belong in a file in the repo.

| Variable | Meaning |
|----------|---------|
| `DEVELOPMENT_TEAM` | Apple Team ID |
| `APP_SIGN_IDENTITY` | `Apple Distribution: <name> (<team id>)` certificate in the login keychain |
| `PKG_SIGN_IDENTITY` | `3rd Party Mac Developer Installer: <name> (<team id>)` certificate |
| `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_PATH` | App Store Connect API key (`.p8`), for uploads |
| `REFRAME_KEYSTORE`, `REFRAME_KEY_ALIAS`, `REFRAME_KEYSTORE_PASS` | Android upload keystore, its alias and password |
| `MAS_PROFILE`, `BUILD_NUMBER` | Path of the Mac App Store provisioning profile; optional build number (default: commit count of `HEAD`) |

Version numbers: the marketing version is `crates/app/Cargo.toml` `version` (`CFBundleShortVersionString`, Android `versionName`), and the build number (`CFBundleVersion`, Android `versionCode`) is `BUILD_NUMBER`, an integer that strictly increases on every upload to the same store record. **macOS and Android take both from `release.sh`; iOS is still fixed at 0.0.1 build 1 (blocker 4).**

## macOS: `.pkg` for the Mac App Store

**Not verified: blockers 6, 7 and 8.** `scripts/release.sh macos` performs these steps. Only step 1 has been run. Prerequisites: Xcode, the Qt 6.9.3 macOS kit (`scripts/install-qt.sh`), an App Store Connect record for `surf.reframe`, and two certificates (Apple Distribution, Mac Installer Distribution) plus a Mac App Store provisioning profile for `surf.reframe`.

1. Build the bundle: `scripts/package-macos.sh` produces `dist/Reframe.app` (release, `macdeployqt`, GPL plug-in removal, licence scan, ad-hoc signature, relocation check, `--selftest`). This part is verified.
2. Embed the profile: `cp <profile>.provisionprofile dist/Reframe.app/Contents/embedded.provisionprofile`.
3. Write `dist/Reframe.entitlements` with the App Sandbox on and only what the app needs. Reframe needs user-selected read-write file access and nothing else: no network, no camera or microphone entitlement until a feature uses it.
   ```xml
   <key>com.apple.security.app-sandbox</key><true/>
   <key>com.apple.security.files.user-selected.read-write</key><true/>
   <key>com.apple.application-identifier</key><string>$DEVELOPMENT_TEAM.surf.reframe</string>
   <key>com.apple.developer.team-identifier</key><string>$DEVELOPMENT_TEAM</string>
   ```
   (Substitute the real values when writing the file; the file is a build output and is not committed.)
4. Sign inside out, then the bundle, hardened runtime on:
   ```sh
   find dist/Reframe.app -type f \( -name '*.dylib' -o -perm -111 \) -not -path '*/MacOS/*' \
     -exec codesign --force --options runtime --timestamp --sign "$APP_SIGN_IDENTITY" {} +
   codesign --force --options runtime --timestamp --entitlements dist/Reframe.entitlements \
     --sign "$APP_SIGN_IDENTITY" dist/Reframe.app
   codesign --verify --deep --strict dist/Reframe.app
   ```
5. Build the installer package:
   ```sh
   productbuild --component dist/Reframe.app /Applications \
     --sign "$PKG_SIGN_IDENTITY" dist/Reframe.pkg
   ```
6. Validate and upload with Transporter, or `xcrun altool --validate-app` then `--upload-app -f dist/Reframe.pkg -t macos --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"`.

Direct distribution outside the store would need a Developer ID signature and `notarytool` instead; it is not planned, and the result would still not go on GitHub Releases.

## iOS: `.ipa`

**Not runnable: blockers 1, 2, 3, 4 and 7.** The procedure below is the target once they are resolved.

Prerequisites: Xcode, the Qt 6.9.3 iOS kit, the vendored FFmpeg for `aarch64-apple-ios` (`cargo xtask ffmpeg --target aarch64-apple-ios`), an App Store Connect record, and an Apple Distribution certificate with an App Store provisioning profile for `surf.reframe` (Xcode automatic signing can create both once `DEVELOPMENT_TEAM` is set).

1. Build the release Rust library: `cargo rustc --release --locked -p reframe-mobile --lib --crate-type staticlib --target aarch64-apple-ios`, and configure CMake (Xcode generator) for `iphoneos` with `REFRAME_RUST_LIB` pointing at it. The Xcode target embeds the FFmpeg dylibs into `Frameworks/` as one of its own build steps (blocker 3), so they are signed with the app.
2. Archive; this is the only step that signs:
   ```sh
   xcodebuild -project ios/build/ReframeIos.xcodeproj -scheme Reframe -configuration Release \
     -sdk iphoneos -destination 'generic/platform=iOS' -archivePath dist/Reframe.xcarchive \
     DEVELOPMENT_TEAM="$DEVELOPMENT_TEAM" -allowProvisioningUpdates archive
   ```
   Nothing may modify `dist/Reframe.xcarchive` after this command.
3. Export `dist/ExportOptions.plist` (not committed) with `method` = `app-store-connect`, `teamID` = the Team ID, `signingStyle` = `automatic`, then:
   ```sh
   xcodebuild -exportArchive -archivePath dist/Reframe.xcarchive \
     -exportOptionsPlist dist/ExportOptions.plist -exportPath dist/ipa -allowProvisioningUpdates
   ```
   The result is `dist/ipa/Reframe.ipa`. Run `scripts/check-ffmpeg-bundle.sh` and `scripts/check-qt-licenses.sh` on the unzipped `.ipa`'s app; they only read it.
4. Upload: Transporter, or `xcrun altool --upload-app -f dist/ipa/Reframe.ipa -t ios --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"`.

## Android: `.aab`

**Not verified: blocker 5.** `scripts/release.sh android` performs these steps.

Prerequisites: the Android SDK and NDK from [Mobile Build](./mobile-build.md#versions), JDK 17, a Play Console app for `surf.reframe` with Play App Signing on, and an **upload keystore** created once and kept outside the repository:

```sh
keytool -genkeypair -v -keystore "$REFRAME_KEYSTORE" -alias "$REFRAME_KEY_ALIAS" \
  -keyalg RSA -keysize 4096 -validity 10000
```

Losing the upload key is recoverable through Play support; the signing key itself stays with Google.

1. Build the release library and Gradle project, with `android-version-code` (increasing integer) and `android-version-name` written into `deployment-settings.json` by the script (blockers 4 and 5). Today `scripts/android-build.sh` produces only a debug APK.
2. Produce the bundle with the same `deployment-settings.json`:
   ```sh
   "$REFRAME_QT_KITS/macos/bin/androiddeployqt" --output android/build/apk \
     --input android/build/apk/deployment-settings.json --android-platform android-36 \
     --aab --release \
     --sign "$REFRAME_KEYSTORE" "$REFRAME_KEY_ALIAS" --storepass "$REFRAME_KEYSTORE_PASS"
   ```
   The result is `android/build/apk/build/outputs/bundle/release/apk-release.aab`.
3. Scan it: `scripts/check-qt-licenses.sh <path>.aab`. The script accepts an APK; an AAB is a zip, so unzip it first if the scan rejects it.
4. Upload the `.aab` in Play Console (Internal testing first). Play requires `targetSdkVersion` 35 or newer for new apps; the build uses 35.

Only `arm64-v8a` is built. Play accepts a 64-bit-only bundle; an x86_64 emulator slice is not shipped.

## Store listing checklist

- **Privacy**: both stores ask for a privacy declaration. Reframe collects nothing and has no INTERNET permission; the one network use, a user-confirmed model download, is described in [Security](./security.md#network).
- **Export compliance (Apple)**: answer the encryption question yourself; the app implements no encryption of its own.
- **Play Data safety form**: "no data collected, no data shared".
- **Content rating, target audience, screenshots** are the owner's, and screenshots are never used as test evidence.
