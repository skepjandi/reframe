#!/usr/bin/env bash
# Installs the Qt kits into $REFRAME_QT_ROOT (default ~/Qt): the desktop kit of this computer (macOS or Linux),
# Android arm64-v8a and, on macOS, iOS. `scripts/install-qt.sh android` leaves iOS out, `desktop` both phones. Uses aqtinstall, the community installer for Qt's own download servers (no interactive installer, no Qt account).
# Build-time download only; checksum pinning: aqtinstall verifies each archive's published SHA-256.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/qt-env.sh
AQT_VERSION=3.3.0
VENV="$REFRAME_QT_ROOT/.aqt-venv"

mkdir -p "$REFRAME_QT_ROOT"
if [ ! -x "$VENV/bin/aqt" ]; then
  python3 -m venv "$VENV"
  "$VENV/bin/pip" install --quiet "aqtinstall==$AQT_VERSION"
fi
AQT="$VENV/bin/aqt"
V="$REFRAME_QT_VERSION"
# qtshadertools is LGPL; no GPL-only module is installed (scripts/check-qt-licenses.sh enforces it on bundles).
if [ "$(uname -s)" = Darwin ]; then host=(mac clang_64); else host=(linux linux_gcc_64); fi
[ -x "$REFRAME_QT_HOST_KIT/bin/qmake" ] || "$AQT" install-qt "${host[0]}" desktop "$V" "${host[1]}" -m qtshadertools -O "$REFRAME_QT_ROOT"
[ "${1:-all}" = desktop ] || [ -x "$REFRAME_QT_KITS/android_arm64_v8a/bin/qmake" ] || "$AQT" install-qt all_os android "$V" android_arm64_v8a -m qtshadertools -O "$REFRAME_QT_ROOT"
if [ "$(uname -s)" = Darwin ] && [ "${1:-all}" = all ]; then
  [ -x "$REFRAME_QT_KITS/ios/bin/qmake" ] || "$AQT" install-qt mac ios "$V" ios -m qtshadertools -O "$REFRAME_QT_ROOT"
fi
echo "install-qt: Qt $V in $REFRAME_QT_KITS: $(ls "$REFRAME_QT_KITS" | tr '\n' ' ')"
