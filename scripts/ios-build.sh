#!/usr/bin/env bash
# Builds Reframe.app for the iOS simulator (x86_64-apple-ios, Qt 6.9.3 for iOS, static):
#   cargo (cxx-qt, iOS qmake) -> libreframe_mobile.a -> CMake (Xcode generator) + xcodebuild -> .app
# Output: ios/build/Debug-iphonesimulator/Reframe.app
# Why x86_64: Qt's official iOS kit ships arm64 = device only and x86_64 = simulator only (no arm64
# simulator slice), so the simulator app must be x86_64 and runs under Rosetta on Apple silicon.
# Device builds (aarch64-apple-ios) need a development team and provisioning profile that only the
# owner has: set TARGET=device DEVELOPMENT_TEAM=<id> to try; it is NOT verified here.
# Prerequisites: scripts/install-qt.sh, Xcode, cmake, rustup target x86_64-apple-ios.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/qt-env.sh

TARGET="${TARGET:-simulator}"
case "$TARGET" in
  simulator) RUST_TARGET=x86_64-apple-ios; SDK=iphonesimulator; ARCH=x86_64 ;;
  device) RUST_TARGET=aarch64-apple-ios; SDK=iphoneos; ARCH=arm64 ;;
  *) echo "ios-build: TARGET must be simulator or device" >&2; exit 2 ;;
esac
KIT="$REFRAME_QT_KITS/ios"
HOST_KIT="$REFRAME_QT_KITS/macos"
[ -x "$KIT/bin/qmake" ] || { echo "ios-build: missing $KIT (run scripts/install-qt.sh)" >&2; exit 1; }

export QMAKE="$KIT/bin/qmake"
# (arm64 only) Qt 6.9's headers use __yield() without <arm_acle.h>, which current Xcode clang rejects (error:
# implicitly declaring library function '__yield'); force-including the header fixes it. Qt's minimum
# is iOS 16; without this cc-rs targets the SDK's own version (26.x).
export IPHONEOS_DEPLOYMENT_TARGET=16.0
RUST_TARGET_ENV="${RUST_TARGET//-/_}"
# Xcode's own compilers, whatever else is on PATH (an NDK clang on PATH cannot parse the iOS 26 SDK's libc++).
export "CC_${RUST_TARGET_ENV}=$(xcrun -f clang)" "CXX_${RUST_TARGET_ENV}=$(xcrun -f clang++)"
[ "$ARCH" = arm64 ] && export "CXXFLAGS_${RUST_TARGET_ENV}=-include arm_acle.h"

# The vendored LGPL FFmpeg for this target (`cargo xtask ffmpeg --target $RUST_TARGET`):
# rusty_ffmpeg's build script needs it for bindgen and pkg-config. These stay OUT of the global
# .cargo/config.toml (which points at the macOS build) and are exported only here.
# PKG_CONFIG_ALLOW_CROSS=1 stops the pkg-config crate from refusing the iOS probe;
# FFMPEG_LINK_MODE=dynamic links the shared dylibs (invariant 7: FFmpeg is never static);
# BINDGEN_EXTRA_CLANG_ARGS makes bindgen parse the headers against the target SDK.
FFMPEG_PREFIX="$PWD/vendor/ffmpeg/$RUST_TARGET"
[ -f "$FFMPEG_PREFIX/lib/pkgconfig/libavcodec.pc" ] || {
  echo "ios-build: no FFmpeg build for $RUST_TARGET at $FFMPEG_PREFIX" >&2
  echo "ios-build: run: cargo xtask ffmpeg --target $RUST_TARGET" >&2
  exit 1
}
export FFMPEG_PKG_CONFIG_PATH="$FFMPEG_PREFIX/lib/pkgconfig"
export PKG_CONFIG_ALLOW_CROSS=1
export FFMPEG_LINK_MODE=dynamic
export BINDGEN_EXTRA_CLANG_ARGS="-isysroot $(xcrun --sdk "$SDK" --show-sdk-path)"

# Qt for iOS is static: only the staticlib is wanted (the cdylib crate type would fail to link).
cargo rustc --locked -p reframe-mobile --lib --crate-type staticlib --target "$RUST_TARGET"
LIB="$PWD/target/$RUST_TARGET/debug/libreframe_mobile.a"

BUILD=ios/build
rm -rf "$BUILD"
cmake -S ios -B "$BUILD" -G Xcode \
  -DCMAKE_TOOLCHAIN_FILE="$KIT/lib/cmake/Qt6/qt.toolchain.cmake" \
  -DQT_HOST_PATH="$HOST_KIT" \
  -DCMAKE_SYSTEM_NAME=iOS -DCMAKE_OSX_SYSROOT="$SDK" -DCMAKE_OSX_ARCHITECTURES=$ARCH \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=16.0 \
  -DREFRAME_RUST_LIB="$LIB" -DREFRAME_FFMPEG_PREFIX="$FFMPEG_PREFIX" \
  ${DEVELOPMENT_TEAM:+-DCMAKE_XCODE_ATTRIBUTE_DEVELOPMENT_TEAM=$DEVELOPMENT_TEAM}
signing=(ARCHS=$ARCH ONLY_ACTIVE_ARCH=YES)
[ "$TARGET" = simulator ] && signing+=(CODE_SIGNING_ALLOWED=NO)
xcodebuild -project "$BUILD/ReframeIos.xcodeproj" -scheme Reframe -configuration Debug -sdk "$SDK" \
  -destination "generic/platform=$([ "$TARGET" = simulator ] && echo 'iOS Simulator' || echo iOS)" \
  "${signing[@]}" build > "$BUILD/xcodebuild.log" 2>&1 || { tail -n 40 "$BUILD/xcodebuild.log" >&2; exit 1; }
APP="$BUILD/Debug-$SDK/Reframe.app"
[ -d "$APP" ] || { echo "ios-build: no app at $APP" >&2; exit 1; }
# The FFmpeg dylibs the executable links by their @rpath install names (the major-version
# names, e.g. libavcodec-reframe.63.dylib); embedding them keeps the app self-contained
# (they are LGPL, shared-linked — invariant 7). The major names are symlinks, so -L copies the
# files they point at under the names the load commands ask for.
mkdir -p "$APP/Frameworks"
for f in "$FFMPEG_PREFIX"/lib/lib*-reframe.*.dylib; do
  case "$(basename "$f")" in
    *-reframe.[0-9]*.dylib) ;;
    *) continue ;;
  esac
  case "$(basename "$f")" in
    *.[0-9]*.[0-9]*.[0-9]*.dylib) continue ;;
  esac
  cp -fL "$f" "$APP/Frameworks/"
done
scripts/check-qt-licenses.sh "$APP"
scripts/check-ffmpeg-bundle.sh "$APP"
echo "ios-build: PASS $APP ($(du -sh "$APP" | cut -f1))"
