#!/usr/bin/env bash
# Builds a debug APK of the Qt shell for Android (arm64-v8a) without Qt Creator or CMake:
#   cargo (cxx-qt, Qt for Android's qmake) -> libreframe_mobile.so -> androiddeployqt (Gradle) -> APK.
# Output: android/build/apk/build/outputs/apk/debug/apk-debug.apk (path printed at the end).
# Prerequisites: scripts/install-qt.sh, Android SDK + NDK, JDK 17, rustup target aarch64-linux-android.
# Env: PROFILE=dev|release (default dev).
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/qt-env.sh

ABI=arm64-v8a
RUST_TARGET=aarch64-linux-android
KIT="$REFRAME_QT_KITS/android_arm64_v8a"
HOST_KIT="$REFRAME_QT_HOST_KIT"
NDK_HOST="$ANDROID_NDK_HOST"
NDK_BIN="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/$NDK_HOST/bin"
PROFILE="${PROFILE:-dev}"
for need in "$KIT/bin/qmake" "$HOST_KIT/bin/androiddeployqt" "$NDK_BIN/aarch64-linux-android${ANDROID_API_LEVEL}-clang"; do
  [ -e "$need" ] || { echo "android-build: missing $need (run scripts/install-qt.sh / install the NDK)" >&2; exit 1; }
done
if [ -z "${JAVA_HOME:-}" ]; then JAVA_HOME="$(/usr/libexec/java_home -v 17 2>/dev/null || true)"; fi
export JAVA_HOME

# cxx-qt-build links `-lQt6Core`, but Qt for Android names its libraries `libQt6Core_arm64-v8a.so`.
# Unsuffixed symlinks give the linker something to find; the DT_NEEDED entries still carry the real SONAMEs
# (verified below). Upstream fix: qt-build-utils should link the ABI-suffixed names on Android.
SHIM="$PWD/target/qtshim-android-$ABI"
rm -rf "$SHIM"; mkdir -p "$SHIM"
for f in "$KIT"/lib/libQt6*_"$ABI".so; do
  name="$(basename "$f" "_$ABI.so")"
  ln -s "$f" "$SHIM/$name.so"
done
# whisper-rs-sys picks `ggml-blas` with `cfg!(target_os = "macos")` in its build script, which describes the HOST:
# building for Android on macOS links a library whisper.cpp does not build there. An empty archive satisfies the
# link and nothing references it. Upstream fix: use CARGO_CFG_TARGET_OS.
"$NDK_BIN/llvm-ar" rcs "$SHIM/libggml-blas.a"

export PATH="$NDK_BIN:$PATH"
export QMAKE="$KIT/bin/qmake"
export CC_aarch64_linux_android="aarch64-linux-android${ANDROID_API_LEVEL}-clang"
export CXX_aarch64_linux_android="aarch64-linux-android${ANDROID_API_LEVEL}-clang++"
export AR_aarch64_linux_android=llvm-ar

# The vendored LGPL FFmpeg for Android arm64 (`cargo xtask ffmpeg --target aarch64-linux-android`).
# These stay OUT of the global .cargo/config.toml (which points at the macOS build).
FFMPEG_PREFIX="$PWD/vendor/ffmpeg/$RUST_TARGET"
[ -f "$FFMPEG_PREFIX/lib/pkgconfig/libavcodec.pc" ] || {
  echo "android-build: no FFmpeg build for $RUST_TARGET at $FFMPEG_PREFIX" >&2
  echo "android-build: run: cargo xtask ffmpeg --target $RUST_TARGET" >&2
  exit 1
}
export FFMPEG_PKG_CONFIG_PATH="$FFMPEG_PREFIX/lib/pkgconfig"
export PKG_CONFIG_ALLOW_CROSS=1
export FFMPEG_LINK_MODE=dynamic
export BINDGEN_EXTRA_CLANG_ARGS="--sysroot=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/$NDK_HOST/sysroot --target=aarch64-linux-android${ANDROID_API_LEVEL}"
# androiddeployqt packs these next to the app library; Android resolves DT_NEEDED by SONAME there.
FFMPEG_LIBS="$(ls "$FFMPEG_PREFIX"/lib/lib*-reframe.so | paste -sd, -)"

cargo_profile_args=()
profile_dir=debug
if [ "$PROFILE" = release ]; then cargo_profile_args=(--release); profile_dir=release; fi
# The licence folder the app embeds (issue #129): build.rs compiles it in, so the dialog works offline on the phone.
# The path is absolute because build.rs runs in its crate directory.
LICENSES_OUT="$PWD/target/licenses/$RUST_TARGET"
cargo xtask licenses --target "$RUST_TARGET" --qt-version "$REFRAME_QT_VERSION" --out "$LICENSES_OUT"
export REFRAME_LICENSES_DIR="$LICENSES_OUT"
# 16 KB memory pages, which the linker of NDK 27 does not align to by itself (scripts/check-android-pages.sh).
# Set only here: `cargo xtask licenses` above has no --target, so these would reach the linker of this computer,
# which on macOS does not know -z.
export CARGO_ENCODED_RUSTFLAGS="-L${SHIM}"$'\x1f'"-Clink-arg=-Wl,-z,max-page-size=16384"
cargo build --locked -p reframe-mobile --target "$RUST_TARGET" "${cargo_profile_args[@]}"
SO="${CARGO_TARGET_DIR:-target}/$RUST_TARGET/$profile_dir/libreframe_mobile.so"

# No `grep -q` here: it stops at the first match, the program before it dies of the closed pipe, and
# with pipefail a name that was found counts as missing.
if "$NDK_BIN/llvm-readelf" -d "$SO" | grep NEEDED | grep -E 'libQt6[A-Za-z0-9]*\.so\]' >/dev/null; then
  echo "android-build: $SO has an unsuffixed Qt NEEDED entry; it would not load on a device" >&2; exit 1
fi
"$NDK_BIN/llvm-nm" -D --defined-only "$SO" | grep -w main >/dev/null || { echo "android-build: $SO does not export main" >&2; exit 1; }

# androiddeployqt wants libs/<abi>/lib<name>_<abi>.so and the Gradle project directory.
OUT=android/build/apk
rm -rf android/build
mkdir -p "$OUT/libs/$ABI"
cp "$SO" "$OUT/libs/$ABI/libreframe_mobile_$ABI.so"

# The imageformats plug-ins go in android-extra-plugins below: Qt Quick decodes the SVG icon set through
# qsvg (plus libQt6Svg, which androiddeployqt does not pull in for extra plug-ins), and without them
# every icon fails with "Unsupported image format".
PLATFORM_PLUGIN="$KIT/plugins/platforms/libplugins_platforms_qtforandroid_$ABI.so"
VERSION_NAME="${VERSION_NAME:-$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="reframe-app") | .version')}"
VERSION_CODE="${VERSION_CODE:-1}"
jq -n \
  --arg kit "$KIT" --arg host "$HOST_KIT" --arg sdk "$ANDROID_SDK_ROOT" --arg ndk "$ANDROID_NDK_ROOT" \
  --arg ndkhost "$NDK_HOST" --arg abi "$ABI" --arg triple "$RUST_TARGET" --arg plugin "$PLATFORM_PLUGIN" \
  --arg qml "$PWD/crates/app/qml" --arg pkg "$PWD/android/package" \
  --arg stdcpp "$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/$NDK_HOST/sysroot/usr/lib/" \
  --arg bt "$(ls "$ANDROID_SDK_ROOT/build-tools" | sort -V | tail -n 1)" \
  --argjson api "$ANDROID_API_LEVEL" '
  {
    description: "Generated by scripts/android-build.sh for androiddeployqt",
    qt: {($abi): $kit}, qtDataDirectory: {($abi): "."}, qtLibExecsDirectory: {($abi): "libexec"},
    qtLibsDirectory: {($abi): "lib"}, qtPluginsDirectory: {($abi): "plugins"}, qtQmlDirectory: {($abi): "qml"},
    sdk: $sdk, sdkBuildToolsRevision: $bt, ndk: $ndk,
    "toolchain-prefix": "llvm", "tool-prefix": "llvm", useLLVM: true, "toolchain-version": "clang",
    "ndk-host": $ndkhost, abi: $abi, architectures: {($abi): $triple},
    "android-deploy-plugins": $plugin, permissions: [],
    "application-binary": "reframe_mobile",
    "qml-import-paths": "", "qml-root-path": [$qml],
    "qml-importscanner-binary": ($host + "/libexec/qmlimportscanner"),
    "rcc-binary": ($host + "/libexec/rcc"),
    "extraPrefixDirs": [$kit], "extraLibraryDirs": [],
    "android-package-source-directory": $pkg,
    "android-min-sdk-version": ($api | tostring), "android-target-sdk-version": "36",
    zstdCompression: false, "stdcpp-path": $stdcpp
  }' | jq --arg name "$VERSION_NAME" --arg code "$VERSION_CODE" --arg extra "$FFMPEG_LIBS,$KIT/lib/libQt6Svg_$ABI.so" --arg plugins "$KIT/plugins/imageformats" \
    '. + {"android-extra-plugins": $plugins, "android-version-name": $name, "android-version-code": $code, "android-extra-libs": $extra}' > "$OUT/deployment-settings.json"

# Gradle downloads its distribution and Android Gradle Plugin on first use (dev-time network only).
# AAB=1 (scripts/release.sh): signed release bundle with the upload keystore from the environment.
if [ "${AAB:-0}" = 1 ]; then
  : "${REFRAME_KEYSTORE:?}" "${REFRAME_KEY_ALIAS:?}" "${REFRAME_KEYSTORE_PASS:?}"
  "$HOST_KIT/bin/androiddeployqt" --output "$OUT" --input "$OUT/deployment-settings.json" \
    --android-platform android-36 --aab --release \
    --sign "$REFRAME_KEYSTORE" "$REFRAME_KEY_ALIAS" --storepass "$REFRAME_KEYSTORE_PASS"
  AAB_FILE="$(find "$OUT/build/outputs/bundle/release" -name '*.aab' | head -n 1)"
  [ -n "$AAB_FILE" ] || { echo "android-build: no AAB produced" >&2; exit 1; }
  scripts/check-qt-licenses.sh "$AAB_FILE"
  scripts/check-android-permissions.sh "$AAB_FILE"
  scripts/check-android-pages.sh "$AAB_FILE"
  echo "android-build: PASS $AAB_FILE ($(du -h "$AAB_FILE" | cut -f1))"
  exit 0
fi
"$HOST_KIT/bin/androiddeployqt" --output "$OUT" --input "$OUT/deployment-settings.json" \
  --android-platform android-36 --gradle

APK="$(find "$OUT/build/outputs/apk/debug" -name '*.apk' | head -n 1)"
[ -n "$APK" ] || { echo "android-build: no APK produced" >&2; exit 1; }
scripts/check-android-permissions.sh "$APK"
scripts/check-android-pages.sh "$APK"
scripts/check-qt-licenses.sh "$APK"
echo "android-build: PASS $APK ($(du -h "$APK" | cut -f1))"
