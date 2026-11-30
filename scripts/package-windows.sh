#!/usr/bin/env bash
# Builds dist/Reframe-windows-x86_64.zip: release build (MSVC) against the vendored LGPL FFmpeg that
# `cargo xtask ffmpeg --target x86_64-pc-windows-msvc` built with MinGW-w64 under MSYS2 (FFmpeg's
# supported Windows toolchain for the third-party codec libraries), windeployqt, removal of GPL-only
# Qt modules, a licence scan and a `--selftest` run from the unpacked folder.
# Run from Git Bash. Needs Qt 6 for MSVC (QMAKE), the vendored FFmpeg, 7z or zip, LLVM (LIBCLANG_PATH).
# Run in CI by .github/workflows/release.yml. Authenticode signing is not done (needs the owner's certificate).
set -euo pipefail
cd "$(dirname "$0")/.."

: "${QMAKE:?set QMAKE to the Qt 6 MSVC qmake.exe}"
TARGET=x86_64-pc-windows-msvc
FFMPEG_PREFIX="$PWD/vendor/ffmpeg/$TARGET"
QT_BIN="$(dirname "$QMAKE")"
VERSION="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="reframe-app") | .version')"
OUT=Reframe-windows-x86_64.zip
echo "package-windows: Reframe $VERSION, Qt $("$QMAKE" -query QT_VERSION)"

# rusty_ffmpeg links `avcodec.lib` and friends. The pinned build is suffixed (`-reframe`), so expose each
# import library under the name the linker asks for; it still points at the suffixed DLL.
IMPORTS="$FFMPEG_PREFIX/msvc-lib"
rm -rf "$IMPORTS"
mkdir -p "$IMPORTS"
for name in avcodec avdevice avfilter avformat avutil swresample swscale; do
  src="$(ls "$FFMPEG_PREFIX"/lib/"$name"-reframe.lib "$FFMPEG_PREFIX"/lib/lib"$name"-reframe.dll.a 2>/dev/null | head -1)"
  [ -n "$src" ] || { echo "package-windows: no import library for $name" >&2; exit 1; }
  cp "$src" "$IMPORTS/$name.lib"
done
export FFMPEG_LIBS_DIR="$(cygpath -m "$IMPORTS")"
export FFMPEG_INCLUDE_DIR="$(cygpath -m "$FFMPEG_PREFIX/include")"
export FFMPEG_LINK_MODE=dynamic
cargo build --release --locked -p reframe-app
BIN="${CARGO_TARGET_DIR:-target}/release/reframe-app.exe"

APP=dist/Reframe
rm -rf "$APP" "dist/$OUT"
mkdir -p "$APP"
cp "$BIN" "$APP/reframe-app.exe"
cp "$FFMPEG_PREFIX"/bin/*.dll "$APP/"
if ls "$APP"/avutil-*.dll | grep -v -- '-reframe'; then
  echo "package-windows: FFmpeg DLL is missing the -reframe suffix" >&2
  exit 1
fi

# The app's QML is compiled into the binary; --qmldir lets windeployqt find the QML imports it needs.
"$QT_BIN/windeployqt.exe" --release --qmldir crates/app/qml --no-translations --no-system-d3d-compiler \
  --no-opengl-sw "$(cygpath -w "$APP/reframe-app.exe")"
rm -rf "$APP/sqldrivers"
scripts/check-qt-licenses.sh --delete "$APP"

# Run from the folder with the build machine's Qt and FFmpeg off PATH.
env -i SYSTEMROOT="$SYSTEMROOT" PATH="/c/Windows/System32" QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
  "$APP/reframe-app.exe" --selftest

(cd dist && 7z a -tzip -mx=9 "$OUT" Reframe > /dev/null)
(cd dist && sha256sum "$OUT")
echo "package-windows: dist/$OUT"
