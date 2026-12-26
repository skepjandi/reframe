#!/usr/bin/env bash
# Builds dist/Reframe-windows-x86_64.zip and dist/Reframe-windows-x86_64-setup.exe: release build (MSVC)
# against the vendored LGPL FFmpeg that `cargo xtask ffmpeg --target x86_64-pc-windows-msvc` built with
# MinGW-w64 under MSYS2 (FFmpeg's supported Windows toolchain for the third-party codec libraries),
# windeployqt, removal of GPL-only Qt modules, a licence scan and a `--selftest` run from the unpacked
# folder. The setup.exe (Inno Setup, scripts/windows-installer.iss, per-user) wraps the same verified
# folder; it is installed silently into a temp folder and `--selftest` is run from there too.
# Run from Git Bash. Needs Qt 6 for MSVC (QMAKE), the vendored FFmpeg, 7z or zip, LLVM (LIBCLANG_PATH) and
# Inno Setup 6 (ISCC, default C:\Program Files (x86)\Inno Setup 6\ISCC.exe).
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

source scripts/windows-ffmpeg-env.sh
cargo build --release --locked -p reframe-app
scripts/check-cpu-baseline.sh
BIN="${CARGO_TARGET_DIR:-target}/release/reframe-app.exe"

APP=dist/Reframe
rm -rf "$APP" "dist/$OUT"
mkdir -p "$APP"
cp "$BIN" "$APP/reframe-app.exe"
# The in-app updater (crates/update) rewrites only a folder that carries this marker, never a build run from target/.
echo "$VERSION" > "$APP/reframe-package.txt"
cp "$FFMPEG_PREFIX"/bin/*.dll "$APP/"
if ls "$APP"/avutil-*.dll | grep -v -- '-reframe'; then
  echo "package-windows: FFmpeg DLL is missing the -reframe suffix" >&2
  exit 1
fi

# The app's QML is compiled into the binary; --qmldir lets windeployqt find the QML imports it needs.
"$QT_BIN/windeployqt.exe" --release --qmldir crates/app/qml --no-translations --no-system-d3d-compiler \
  --no-opengl-sw "$(cygpath -w "$APP/reframe-app.exe")"
# No database is used, and the QML debugger has no place in a release.
rm -rf "$APP/sqldrivers" "$APP/qmltooling"
# windeployqt ships only the windows platform plug-in. The selftest below draws offscreen, and a missing
# platform plug-in opens a blocking message box on Windows instead of exiting (a CI run hung for 46 minutes).
mkdir -p "$APP/platforms"
cp "$(dirname "$QMAKE")/../plugins/platforms/qoffscreen.dll" "$APP/platforms/"
scripts/check-qt-licenses.sh --delete "$APP"

# Licence texts of everything inside. The MinGW libraries that FFmpeg needs bring theirs from MSYS2, copied beside
# the FFmpeg build by the workflow; Microsoft's runtime has terms instead of a licence text.
cargo xtask licenses --target "$TARGET" --qt-version "$("$QMAKE" -query QT_VERSION | tr -d '\r')" --out "$APP/licenses"
mkdir -p "$APP/licenses/system"
if [ -d "$FFMPEG_PREFIX/share/licenses/system" ]; then
  cp "$FFMPEG_PREFIX"/share/licenses/system/*.txt "$APP/licenses/system/"
fi
for library in "$APP"/{msvcp,vcruntime,concrt}*.dll; do
  [ -f "$library" ] || continue
  cat > "$APP/licenses/system/$(basename "$library").txt" <<TERMS
$(basename "$library") is part of the Microsoft Visual C++ runtime, distributed unchanged under the Microsoft
Software License Terms for Visual Studio: https://visualstudio.microsoft.com/license-terms/
TERMS
done
cargo xtask licenses --check "$APP"

# Run from the folder with the build machine's Qt and FFmpeg off PATH.
# /usr/bin/timeout is GNU's; a bare `timeout` finds Windows' own TIMEOUT.EXE (different syntax) once PATH is scrubbed.
selftest() {
  /usr/bin/timeout 180 env -i SYSTEMROOT="$SYSTEMROOT" PATH="/c/Windows/System32" QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
    "$1/reframe-app.exe" --selftest
}
selftest "$APP"

(cd dist && 7z a -tzip -mx=9 "$OUT" Reframe > /dev/null)

ISCC="${ISCC:-/c/Program Files (x86)/Inno Setup 6/ISCC.exe}"
[ -x "$ISCC" ] || { echo "package-windows: Inno Setup not found at $ISCC (set ISCC)" >&2; exit 1; }
SETUP=Reframe-windows-x86_64-setup.exe
rm -f "dist/$SETUP"
# MSYS_NO_PATHCONV: Git Bash must not rewrite the installer's /SWITCHES as paths.
export MSYS_NO_PATHCONV=1
REFRAME_VERSION="$VERSION" "$ISCC" "$(cygpath -w scripts/windows-installer.iss)" > dist/iscc.log || { cat dist/iscc.log >&2; exit 1; }
[ -f "dist/$SETUP" ] || { echo "package-windows: Inno Setup did not produce dist/$SETUP" >&2; exit 1; }

INSTALL="$(mktemp -d)"
"dist/$SETUP" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART "/DIR=$(cygpath -w "$INSTALL")" "/LOG=$(cygpath -w "$PWD/dist/setup.log")"
for f in reframe-app.exe reframe-package.txt; do
  [ -f "$INSTALL/$f" ] || { echo "package-windows: the installer did not install $f" >&2; cat dist/setup.log >&2; exit 1; }
done
selftest "$INSTALL"

(cd dist && sha256sum "$OUT" "$SETUP")
echo "package-windows: dist/$OUT dist/$SETUP"
