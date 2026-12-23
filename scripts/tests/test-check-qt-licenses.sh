#!/usr/bin/env bash
# Tests for scripts/check-qt-licenses.sh: clean trees pass, every banned name fails, archives are read.
set -uo pipefail
cd "$(dirname "$0")/../.."
CHECK=scripts/check-qt-licenses.sh
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
failures=0
expect() { # expect <0|1> <description> <args...>
  local want="$1" what="$2"; shift 2
  "$CHECK" "$@" >/dev/null 2>&1
  local got=$?
  if [ "$got" -eq "$want" ]; then echo "PASS $what"; else echo "FAIL $what (exit $got, wanted $want)"; failures=$((failures + 1)); fi
}

mkdir -p "$tmp/clean/Frameworks/QtCore.framework" "$tmp/clean/PlugIns/platforms" "$tmp/clean/qml/QtQuick/Controls"
touch "$tmp/clean/Frameworks/QtCore.framework/QtCore" "$tmp/clean/PlugIns/platforms/libqcocoa.dylib" \
  "$tmp/clean/Frameworks/libQt6Quick_arm64-v8a.so" "$tmp/clean/qml/QtQuick/Controls/libqtquickcontrols2plugin.dylib"
expect 0 "clean bundle passes" "$tmp/clean"

touch "$tmp/clean/PlugIns/libcocoaprintersupport.dylib"
printf 'x\0libQt6Quick.so.6\0QtQuick.framework/QtQuick\0Qt6Qml.dll\0' > "$tmp/clean/program.so"
expect 0 "the print plug-in and ordinary linked modules pass" "$tmp/clean"

for name in libQt6Quick3D.so.6 Qt6Mqtt.dll @rpath/QtGraphs.framework/Versions/A/QtGraphs QT6HTTPSERVER.dll; do
  rm -rf "$tmp/bad"; mkdir -p "$tmp/bad"; printf 'ELF\0%s\0' "$name" > "$tmp/bad/program.so"
  expect 1 "a library that links $name fails" "$tmp/bad"
  mv "$tmp/bad/program.so" "$tmp/bad/program"; chmod +x "$tmp/bad/program"
  expect 1 "a program that links $name fails" "$tmp/bad"
done

for name in libQt6Quick3D.so QtGraphs.framework libQt6Graphs_arm64-v8a.so libqtquicktimelineplugin.dylib \
  QtVirtualKeyboard libQt6Lottie.so Qt6Mqtt.dll libQt6Grpc.so Qt6HttpServer.dll QtNetworkAuth libQt6CoAP.so \
  libQt6QmlCompiler.a QtWaylandCompositor Qt6Quick3DPhysics.dll Qt6CanvasPainter.dll; do
  rm -rf "$tmp/bad"; mkdir -p "$tmp/bad/lib"; touch "$tmp/bad/lib/$name"
  expect 1 "seeded violation $name fails" "$tmp/bad"
done

rm -rf "$tmp/bad"; mkdir -p "$tmp/bad/a/QtQuick3D"; touch "$tmp/bad/a/QtQuick3D/qmldir"
expect 1 "banned directory fails" "$tmp/bad"

mkdir -p "$tmp/grpc-tools-parent/inner"; touch "$tmp/grpc-tools-parent/inner/libQt6Core.so"
expect 0 "banned word in the scanned root's own path is ignored" "$tmp/grpc-tools-parent/inner"

( cd "$tmp/clean" && zip -qr "$tmp/clean.apk" . )
( cd "$tmp" && rm -rf bad && mkdir -p bad/lib && touch bad/lib/libQt6Quick3D_arm64-v8a.so && cd bad && zip -qr "$tmp/bad.apk" . )
expect 0 "clean apk passes" "$tmp/clean.apk"
expect 1 "apk with Quick3D fails" "$tmp/bad.apk"
expect 1 "one bad among several targets fails" "$tmp/clean" "$tmp/bad.apk"
expect 2 "missing path is a usage error" "$tmp/does-not-exist"
rm -rf "$tmp/del"; mkdir -p "$tmp/del/Frameworks/QtQuick3D.framework" "$tmp/del/PlugIns"
touch "$tmp/del/Frameworks/QtQuick3D.framework/QtQuick3D" "$tmp/del/PlugIns/libqtvirtualkeyboardplugin.dylib" "$tmp/del/PlugIns/libqcocoa.dylib"
expect 1 "delete fixture is dirty before --delete" "$tmp/del"
expect 0 "--delete removes banned names and then passes" --delete "$tmp/del"
[ -e "$tmp/del/PlugIns/libqcocoa.dylib" ] && [ ! -e "$tmp/del/Frameworks/QtQuick3D.framework" ] \
  && echo "PASS --delete kept clean files and removed banned directories" || { echo "FAIL --delete result"; failures=$((failures + 1)); }
expect 2 "no arguments is a usage error"

[ "$failures" -eq 0 ] && echo "all passed" || { echo "$failures failed"; exit 1; }
