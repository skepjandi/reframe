#!/usr/bin/env bash
# Builds Reframe.app for the iOS simulator (x86_64-apple-ios, Qt 6.9.3 for iOS, static):
#   cargo (cxx-qt, iOS qmake) -> libreframe_mobile.a -> CMake (Xcode generator) + xcodebuild -> .app
# Output: ios/build/Debug-iphonesimulator/Reframe.app
# Why x86_64: Qt's official iOS kit ships arm64 = device only and x86_64 = simulator only (no arm64
# simulator slice), so the simulator app must be x86_64 and runs under Rosetta on Apple silicon.
# Device builds (aarch64-apple-ios): TARGET=device DEVELOPMENT_TEAM=<id>. With ARCHIVE=1 (scripts/release.sh
# ios) it archives a Release build, exports the signed App Store .ipa and checks the unzipped app; that
# needs an Apple Distribution identity and an App Store profile for surf.reframe (Xcode automatic signing).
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
VERSION="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="reframe-app") | .version')"
BUILD_NUMBER="${BUILD_NUMBER:-1}"
profile_dir=debug; cargo_release=()
if [ "${ARCHIVE:-0}" = 1 ]; then profile_dir=release; cargo_release=(--release); fi
# The licence folder the app embeds (issue #129): build.rs compiles it in, so the dialog works offline on the phone.
# The path is absolute because build.rs runs in its crate directory.
LICENSES_OUT="$PWD/target/licenses/$RUST_TARGET"
cargo xtask licenses --target "$RUST_TARGET" --qt-version "$REFRAME_QT_VERSION" --out "$LICENSES_OUT"
export REFRAME_LICENSES_DIR="$LICENSES_OUT"
cargo rustc --locked -p reframe-mobile --lib --crate-type staticlib --target "$RUST_TARGET" ${cargo_release[@]+"${cargo_release[@]}"}
LIB="$(cd "${CARGO_TARGET_DIR:-target}" && pwd)/$RUST_TARGET/$profile_dir/libreframe_mobile.a"

# Apple wants a privacy manifest beside each program that reads file sizes and the like: the app has its own
# (ios/PrivacyInfo.xcprivacy), and these two libraries of FFmpeg need one, too.
PRIVACY_FRAMEWORKS="libavformat-reframe libavutil-reframe"
for lib in $PRIVACY_FRAMEWORKS; do
  cp ios/ffmpeg/PrivacyInfo.xcprivacy "$FFMPEG_PREFIX/Frameworks/$lib.framework/"
done

BUILD=ios/build
rm -rf "$BUILD"
cmake -S ios -B "$BUILD" -G Xcode \
  -DCMAKE_TOOLCHAIN_FILE="$KIT/lib/cmake/Qt6/qt.toolchain.cmake" \
  -DQT_HOST_PATH="$HOST_KIT" \
  -DCMAKE_SYSTEM_NAME=iOS -DCMAKE_OSX_SYSROOT="$SDK" -DCMAKE_OSX_ARCHITECTURES=$ARCH \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=16.0 \
  -DREFRAME_RUST_LIB="$LIB" -DREFRAME_FFMPEG_PREFIX="$FFMPEG_PREFIX" \
  -DREFRAME_VERSION="$VERSION" -DREFRAME_BUILD="$BUILD_NUMBER" \
  ${DEVELOPMENT_TEAM:+-DCMAKE_XCODE_ATTRIBUTE_DEVELOPMENT_TEAM=$DEVELOPMENT_TEAM}
# Qt writes the Info.plist from its own template. Work that goes on in the background (ios/background_work.mm)
# has to name its tasks in it.
TASKS=surf.reframe.work.*
PLIST="$BUILD/CMakeFiles/Reframe.dir/Info.plist" # the INFOPLIST_FILE of the Xcode project
[ -f "$PLIST" ] || { echo "ios-build: CMake wrote no $PLIST" >&2; exit 1; }
/usr/libexec/PlistBuddy -c 'Add :BGTaskSchedulerPermittedIdentifiers array' \
  -c "Add :BGTaskSchedulerPermittedIdentifiers:0 string $TASKS" "$PLIST"
# Why the app asks to add to Photos (ios/share.mm) and to use the microphone. iOS ends an app that asks without a
# reason. The last two show the app's folder, with projects and exports, in the Files app.
/usr/libexec/PlistBuddy \
  -c 'Add :NSPhotoLibraryAddUsageDescription string Reframe saves the videos and pictures you export to Photos.' \
  -c 'Add :NSMicrophoneUsageDescription string Reframe records your voice when you press Record voice-over.' \
  -c 'Add :UIFileSharingEnabled bool true' -c 'Add :LSSupportsOpeningDocumentsInPlace bool true' "$PLIST"
check_plist() {
  [ "$(/usr/libexec/PlistBuddy -c 'Print :BGTaskSchedulerPermittedIdentifiers:0' "$1/Info.plist" 2>/dev/null)" = "$TASKS" ] \
    || { echo "ios-build: $1 may not work in the background: its Info.plist does not name $TASKS" >&2; exit 1; }
  local key; for key in NSPhotoLibraryAddUsageDescription NSMicrophoneUsageDescription UIFileSharingEnabled; do
    /usr/libexec/PlistBuddy -c "Print :$key" "$1/Info.plist" > /dev/null || { echo "ios-build: $1 lacks $key" >&2; exit 1; }
  done
  local folder; for folder in "$1" $(printf "$1/Frameworks/%s.framework " $PRIVACY_FRAMEWORKS); do
    plutil -lint -s "$folder/PrivacyInfo.xcprivacy" || { echo "ios-build: $folder has no valid privacy manifest" >&2; exit 1; }
  done
}
destination="generic/platform=$([ "$TARGET" = simulator ] && echo 'iOS Simulator' || echo iOS)"

if [ "${ARCHIVE:-0}" = 1 ]; then
  [ "$TARGET" = device ] || { echo "ios-build: ARCHIVE=1 needs TARGET=device" >&2; exit 2; }
  : "${DEVELOPMENT_TEAM:?ios-build: DEVELOPMENT_TEAM is not set}"
  auth=(); [ -z "${ASC_KEY_PATH:-}" ] || auth=(-authenticationKeyPath "$ASC_KEY_PATH" -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
  # Xcode signs the app and its embedded FFmpeg dylibs together here; nothing may touch the archive after.
  xcodebuild -project "$BUILD/ReframeIos.xcodeproj" -scheme Reframe -configuration Release -sdk "$SDK" \
    -destination "$destination" -archivePath "$BUILD/Reframe.xcarchive" ARCHS=$ARCH \
    DEVELOPMENT_TEAM="$DEVELOPMENT_TEAM" -allowProvisioningUpdates ${auth[@]+"${auth[@]}"} archive > "$BUILD/xcodebuild.log" 2>&1 \
    || { tail -n 40 "$BUILD/xcodebuild.log" >&2; exit 1; }
  signing_xml='<key>signingStyle</key><string>automatic</string>'
  if [ -n "${IOS_PROFILE_NAME:-}" ]; then
    # Manual signing with an App Store profile for surf.reframe installed from the developer portal.
    signing_xml="<key>signingStyle</key><string>manual</string><key>signingCertificate</key><string>iOS Distribution</string><key>provisioningProfiles</key><dict><key>surf.reframe</key><string>${IOS_PROFILE_NAME}</string></dict>"
  fi
  cat > "$BUILD/ExportOptions.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>method</key><string>app-store-connect</string>
  <key>teamID</key><string>${DEVELOPMENT_TEAM}</string>
  ${signing_xml}
  <key>destination</key><string>export</string>
</dict></plist>
PLIST
  xcodebuild -exportArchive -archivePath "$BUILD/Reframe.xcarchive" -exportOptionsPlist "$BUILD/ExportOptions.plist" \
    -exportPath "$BUILD/ipa" -allowProvisioningUpdates ${auth[@]+"${auth[@]}"} > "$BUILD/export.log" 2>&1 \
    || { tail -n 40 "$BUILD/export.log" >&2; exit 1; }
  IPA="$(find "$BUILD/ipa" -name '*.ipa' | head -n 1)"
  [ -n "$IPA" ] || { echo "ios-build: no .ipa exported" >&2; exit 1; }
  CHECK="$(mktemp -d)"; trap 'rm -rf "$CHECK"' EXIT
  unzip -q "$IPA" -d "$CHECK"
  codesign --verify --deep --strict "$CHECK/Payload/Reframe.app"
  scripts/check-qt-licenses.sh "$CHECK/Payload/Reframe.app"
  scripts/check-ffmpeg-bundle.sh "$CHECK/Payload/Reframe.app"
  check_plist "$CHECK/Payload/Reframe.app"
  echo "ios-build: PASS $IPA ($(du -h "$IPA" | cut -f1))"
  exit 0
fi

signing=(ARCHS=$ARCH ONLY_ACTIVE_ARCH=YES)
[ "$TARGET" = simulator ] && signing+=(CODE_SIGNING_ALLOWED=NO)
xcodebuild -project "$BUILD/ReframeIos.xcodeproj" -scheme Reframe -configuration Debug -sdk "$SDK" \
  -destination "$destination" "${signing[@]}" build > "$BUILD/xcodebuild.log" 2>&1 \
  || { tail -n 40 "$BUILD/xcodebuild.log" >&2; exit 1; }
APP="$BUILD/Debug-$SDK/Reframe.app"
[ -d "$APP" ] || { echo "ios-build: no app at $APP" >&2; exit 1; }
scripts/check-qt-licenses.sh "$APP"
scripts/check-ffmpeg-bundle.sh "$APP"
check_plist "$APP"
echo "ios-build: PASS $APP ($(du -sh "$APP" | cut -f1))"
