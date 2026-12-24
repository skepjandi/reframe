#!/usr/bin/env bash
# UNVERIFIED: written on macOS and never run on Linux. Release build of the Qt shell on Linux and an AppDir
# outline for packaging. Needs Qt 6.9 (scripts/install-qt.sh's aqtinstall: `aqt install-qt linux desktop 6.9.3
# linux_gcc_64`) or a distribution Qt >= 6.4, plus libxkbcommon, libgl1-mesa-dev and a C++17 compiler.
# Packaging (not scripted): linuxdeploy + linuxdeploy-plugin-qt produce an AppImage/AppDir; run
# scripts/check-qt-licenses.sh --delete on the AppDir, then run `AppDir/usr/bin/reframe-app --selftest` with
# QT_QPA_PLATFORM=offscreen, exactly as scripts/package-macos.sh does.
set -euo pipefail
cd "$(dirname "$0")/.."
QT_PREFIX="${QT_PREFIX:-$HOME/Qt/$(cat .qt-version)/gcc_64}"
export QMAKE="$QT_PREFIX/bin/qmake"
cargo build --release --locked -p reframe-app
env QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software target/release/reframe-app --selftest
echo "build-linux: built target/release/reframe-app (UNVERIFIED script)"
