#!/usr/bin/env bash
# Builds dist/Reframe.app: release build, macdeployqt, removal of GPL-only Qt plug-ins, a licence check,
# an ad-hoc signature check, a relocation check (no reference to the Qt install) and `--selftest` run
# from the bundle with a scrubbed environment.
# Qt: $REFRAME_QT_KITS/macos (aqtinstall, scripts/install-qt.sh) if present, else Homebrew's `qt`.
# Not covered: Developer ID signing and notarisation (need the owner's Apple credentials).
set -euo pipefail
# The Mac App Store installer runs as root and checks the code signature as the user, so every file in
# the bundle must be readable by group and others. A restrictive shell umask (077) once produced a
# package whose 4,427 entries were all 600/700 and were rejected (ITMS-90255).
umask 022
cd "$(dirname "$0")/.."
source scripts/qt-env.sh

if [ -x "$REFRAME_QT_KITS/macos/bin/qmake" ]; then
  QT_PREFIX="$REFRAME_QT_KITS/macos"
else
  QT_PREFIX="$(brew --prefix qt)"
fi
export QMAKE="$QT_PREFIX/bin/qmake"
echo "package-macos: Qt $("$QMAKE" -query QT_VERSION) from $QT_PREFIX"

# Qt 6.9.3's qyieldcpu.h needs <arm_acle.h> under Xcode 26 clang (same error as the iOS build), and the bundle
# declares macOS 12 as its minimum, so compile for that rather than the SDK's own version.
export MACOSX_DEPLOYMENT_TARGET=12.0
export CXXFLAGS_aarch64_apple_darwin="-include arm_acle.h"
cargo build --release --locked -p reframe-app
scripts/check-cpu-baseline.sh
BIN="${CARGO_TARGET_DIR:-target}/release/reframe-app"
# The FFmpeg libraries must be the vendored, uniquely named LGPL build, never a Homebrew FFmpeg.
if otool -L "$BIN" | grep -E 'libav' | grep -v -- '-reframe' ; then
  echo "package-macos: linked FFmpeg library is missing the -reframe suffix" >&2
  exit 1
fi
if otool -L "$BIN" | grep -E '/opt/homebrew/opt/ffmpeg' ; then
  echo "package-macos: linked Homebrew FFmpeg" >&2
  exit 1
fi

APP=dist/Reframe.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/reframe-app"
cp crates/app/assets/brand/Reframe.icns "$APP/Contents/Resources/Reframe.icns"
VERSION="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="reframe-app") | .version')"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>reframe</string>
  <key>CFBundleDisplayName</key><string>reframe</string>
  <key>CFBundleIdentifier</key><string>surf.reframe</string>
  <key>CFBundleExecutable</key><string>reframe-app</string>
  <key>CFBundleIconFile</key><string>Reframe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>${BUILD_NUMBER:-$VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.video</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Reframe records your voice when you press Record voice-over.</string>
</dict>
</plist>
PLIST

# The app's QML is compiled into the binary (qrc); -qmldir lets macdeployqt find the QML imports it needs.
"$QT_PREFIX/bin/macdeployqt" "$APP" -qmldir=crates/app/qml -always-overwrite

# macdeployqt leaves out two things the app cannot start or draw without:
#  - the qmldir and plugins.qmltypes of QtQuick/Templates (its plug-in is copied, the module description is
#    not), so every QtQuick.Controls import fails with "module QtQuick.Templates is not installed";
#  - the SVG image-format plug-in, because nothing in the binary links QtSvg; every vector icon is SVG and
#    would render blank. -executable makes macdeployqt copy the QtSvg framework the plug-in needs and
#    point it at the bundle.
QT_QML="$("$QMAKE" -query QT_INSTALL_QML)"
QT_PLUGINS="$("$QMAKE" -query QT_INSTALL_PLUGINS)"
TEMPLATES="$APP/Contents/Resources/qml/QtQuick/Templates"
mkdir -p "$TEMPLATES"
cp "$QT_QML/QtQuick/Templates/qmldir" "$QT_QML/QtQuick/Templates/plugins.qmltypes" "$TEMPLATES/"
mkdir -p "$APP/Contents/PlugIns/imageformats"
cp "$QT_PLUGINS/imageformats/libqsvg.dylib" "$APP/Contents/PlugIns/imageformats/"
"$QT_PREFIX/bin/macdeployqt" "$APP" -executable="$APP/Contents/PlugIns/imageformats/libqsvg.dylib" -always-overwrite

# The starter packs (sample sounds, stickers, LUTs, templates) are looked up as assets/packs/manifest.json
# beside Contents/MacOS's Resources folder (crates/session/src/bundled.rs).
mkdir -p "$APP/Contents/Resources/assets"
cp -R assets/packs "$APP/Contents/Resources/assets/packs"

# macdeployqt also copies the SQL driver plug-ins, whose ODBC/PostgreSQL libraries live outside the bundle
# (it prints "ERROR: no file at ..."); the shell links no Qt SQL, so they are removed.
rm -rf "$APP/Contents/PlugIns/sqldrivers"

# macdeployqt copies plug-ins whether or not anything imports them (sibling-project finding).
scripts/check-qt-licenses.sh --delete "$APP"

# Licence texts of everything inside, for the Licences page and for anyone who opens the bundle.
cargo xtask licenses --target aarch64-apple-darwin --qt-version "$("$QMAKE" -query QT_VERSION)" \
  --out "$APP/Contents/Resources/licenses"
cargo xtask licenses --check "$APP"

# Deleting files invalidates the signature macdeployqt applied: sign again ad hoc and verify.
# First normalise what the packaging step would otherwise record: modes readable by everyone, and no
# extended attributes (they become AppleDouble `._*` files inside the installer).
chmod -R u+rwX,go+rX "$APP"
xattr -cr "$APP"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

# Relocation: no Mach-O in the bundle may point at the Qt install or Homebrew.
bad=0
while IFS= read -r -d '' f; do
  if file "$f" | grep -q 'Mach-O'; then
    if otool -L "$f" | tail -n +2 | grep -E "$REFRAME_QT_ROOT|/opt/homebrew|/usr/local/(opt|Cellar)" ; then
      echo "package-macos: $f links outside the bundle" >&2; bad=1
    fi
  fi
done < <(find "$APP" -type f -print0)
[ "$bad" -eq 0 ] || exit 1

# The bundle must start by itself: scrubbed environment, the real cocoa platform plug-in (macdeployqt ships
# only that one, no offscreen), so this needs a logged-in GUI session; the window opens and closes at once.
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
if env -i HOME="$HOME" PATH=/usr/bin:/bin \
    "$APP/Contents/MacOS/reframe-app" --selftest >"$log" 2>&1; then
  if grep -qE 'qml:|Error|not found|Unsupported image format' "$log"; then cat "$log"; echo "package-macos: selftest log has warnings" >&2; exit 1; fi
  echo "package-macos: PASS $APP ($(du -sh "$APP" | cut -f1)); selftest exit 0"
else
  cat "$log"; echo "package-macos: FAIL selftest from bundle" >&2; exit 1
fi
