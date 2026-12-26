#!/usr/bin/env bash
# Builds dist/Reframe-linux-x86_64.AppImage: release build against the vendored LGPL FFmpeg
# (`cargo xtask ffmpeg`), linuxdeploy with its Qt plug-in (pinned, checksum-verified), removal of
# GPL-only Qt modules, a licence scan and a `--selftest` run from the AppDir.
# Needs: Qt 6 (QMAKE), the vendored FFmpeg for x86_64-unknown-linux-gnu, curl, file, patchelf.
# Run in CI by .github/workflows/release.yml; also works on a local x86_64 Linux machine.
set -euo pipefail
umask 022
cd "$(dirname "$0")/.."

: "${QMAKE:?set QMAKE to the Qt 6 qmake}"
TARGET=x86_64-unknown-linux-gnu
FFMPEG_PREFIX="$PWD/vendor/ffmpeg/$TARGET"
QT_PREFIX="$("$QMAKE" -query QT_INSTALL_PREFIX)"
VERSION="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="reframe-app") | .version')"
OUT="Reframe-linux-x86_64.AppImage"
echo "package-linux: Reframe $VERSION, Qt $("$QMAKE" -query QT_VERSION) from $QT_PREFIX"

export FFMPEG_PKG_CONFIG_PATH="$FFMPEG_PREFIX/lib/pkgconfig"
cargo build --release --locked -p reframe-app
scripts/check-cpu-baseline.sh
BIN="${CARGO_TARGET_DIR:-target}/release/reframe-app"
if ldd "$BIN" | grep -E 'libav|libsw' | grep -v -- '-reframe'; then
  echo "package-linux: linked FFmpeg library is missing the -reframe suffix" >&2
  exit 1
fi

TOOLS="${REFRAME_TOOLS_DIR:-.cache/linux-tools}"
mkdir -p "$TOOLS"
fetch() { # name url sha256
  local file="$TOOLS/$1"
  if ! { [ -f "$file" ] && echo "$3  $file" | sha256sum -c --status -; }; then
    curl --fail --silent --show-error --location --retry 3 -o "$file" "$2"
    echo "$3  $file" | sha256sum -c -
  fi
  chmod +x "$file"
}
fetch linuxdeploy-x86_64.AppImage \
  https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage \
  c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
fetch linuxdeploy-plugin-qt-x86_64.AppImage \
  https://github.com/linuxdeploy/linuxdeploy-plugin-qt/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-qt-x86_64.AppImage \
  15106be885c1c48a021198e7e1e9a48ce9d02a86dd0a1848f00bdbf3c1c92724

APPDIR=dist/Reframe.AppDir
rm -rf "$APPDIR" "dist/$OUT"
mkdir -p dist
export APPIMAGE_EXTRACT_AND_RUN=1   # CI runners have no FUSE
export PATH="$PWD/$TOOLS:$PATH"
export LD_LIBRARY_PATH="$FFMPEG_PREFIX/lib:$QT_PREFIX/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export QML_SOURCES_PATHS="$PWD/crates/app/qml"
export LINUXDEPLOY_OUTPUT_VERSION="$VERSION"
# The selftest below draws offscreen with the software renderer; the plug-in deploys only xcb by default.
# DEPLOY_PLATFORM_THEMES must stay unset: the plug-in treats any value, even 0, as on and then needs GTK 3.
export EXTRA_PLATFORM_PLUGINS=libqoffscreen.so

linuxdeploy-x86_64.AppImage --appdir "$APPDIR" \
  --executable "$BIN" \
  --desktop-file crates/app/assets/linux/surf.reframe.desktop \
  --icon-file crates/app/assets/brand/icon-256.png --icon-filename reframe \
  --plugin qt

# On GNOME and XFCE the start script of the plug-in asks for GTK 2's theme, which is not inside, and so keeps the
# app from the file dialogs of the desktop (crates/app/src/portal.rs).
HOOK="$APPDIR/apprun-hooks/linuxdeploy-plugin-qt-hook.sh"
sed -i '/^case "${XDG_CURRENT_DESKTOP}"/,/^esac/d' "$HOOK"
if grep -v '^ *#' "$HOOK" | grep QT_QPA_PLATFORMTHEME; then
  echo "package-linux: $HOOK still sets a platform theme" >&2; exit 1
fi
[ -f "$APPDIR/usr/plugins/platformthemes/libqxdgdesktopportal.so" ] || { echo "package-linux: the plug-in for the desktop's file dialogs is missing" >&2; exit 1; }

# The plug-in copies plug-ins whether or not anything imports them (see package-macos.sh).
rm -rf "$APPDIR/usr/plugins/sqldrivers"
scripts/check-qt-licenses.sh --delete "$APPDIR"
chmod -R u+rwX,go+rX "$APPDIR"

# Licence texts of everything inside. A library that came from this system brings its own from there.
LICENSES="$APPDIR/usr/bin/licenses"
cargo xtask licenses --target "$TARGET" --qt-version "$("$QMAKE" -query QT_VERSION)" --out "$LICENSES"
mkdir -p "$LICENSES/system"
for library in "$APPDIR"/usr/lib/*.so*; do
  name="$(basename "$library")"
  package="$(dpkg -S "*/$name" 2> /dev/null | head -n 1 | cut -d: -f1 || true)"
  copyright="/usr/share/doc/$package/copyright"
  if [ -n "$package" ] && [ -f "$copyright" ]; then cp -L "$copyright" "$LICENSES/system/$name.txt"; fi
done
chmod -R u+rwX,go+rX "$LICENSES"
cargo xtask licenses --check "$APPDIR"

# The bundle must run with the build machine's Qt and FFmpeg hidden.
env -i HOME="$HOME" PATH=/usr/bin:/bin QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
  timeout 180 "$APPDIR/usr/bin/reframe-app" --selftest

ARCH=x86_64 linuxdeploy-x86_64.AppImage --appdir "$APPDIR" --output appimage
mv Reframe*.AppImage "dist/$OUT"
(cd dist && sha256sum "$OUT")
echo "package-linux: dist/$OUT"
