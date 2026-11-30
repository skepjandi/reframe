#!/usr/bin/env bash
# Installs the debug APK from scripts/android-build.sh on the running emulator or device (or boots the
# Medium_Phone AVD headless), launches it with `--selftest` (main.qml loads, then Qt.quit()) and asserts
# from logcat that the app exited on its own with no QML error and no crash.
# The argument reaches the app as the intent extra `applicationArguments`, which Qt's QtActivity turns into
# `argv` of the exported `main` (verified in logcat: argv=[.../libreframe_mobile_arm64-v8a.so, --selftest]).
# Env: ANDROID_SERIAL (use that device), AVD (default Medium_Phone), KEEP_EMULATOR=1.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/qt-env.sh

ADB="$ANDROID_SDK_ROOT/platform-tools/adb"
EMU="$ANDROID_SDK_ROOT/emulator/emulator"
APK=android/build/apk/build/outputs/apk/debug/apk-debug.apk
PKG=surf.reframe
[ -f "$APK" ] || { echo "android-run-selftest: missing $APK; run scripts/android-build.sh first" >&2; exit 2; }

started_emulator=0
if [ -z "${ANDROID_SERIAL:-}" ] && ! "$ADB" devices | grep -qw device; then
  AVD="${AVD:-Medium_Phone}"
  echo "android-run-selftest: booting AVD $AVD headless"
  nohup "$EMU" -avd "$AVD" -no-window -no-audio -no-snapshot -gpu swiftshader_indirect >/tmp/reframe-emulator.log 2>&1 &
  started_emulator=1
fi
cleanup() { [ "$started_emulator" = 1 ] && [ "${KEEP_EMULATOR:-0}" != 1 ] && "$ADB" emu kill >/dev/null 2>&1 || true; }
trap cleanup EXIT

"$ADB" wait-for-device
for _ in $(seq 1 120); do
  [ "$("$ADB" shell getprop sys.boot_completed | tr -d '\r')" = 1 ] && break
  sleep 2
done
[ "$("$ADB" shell getprop sys.boot_completed | tr -d '\r')" = 1 ] || { echo "android-run-selftest: device did not boot" >&2; exit 1; }
abi="$("$ADB" shell getprop ro.product.cpu.abi | tr -d '\r')"
[ "$abi" = arm64-v8a ] || { echo "android-run-selftest: device ABI is $abi, the APK is arm64-v8a only" >&2; exit 1; }

"$ADB" install -r "$APK" >/dev/null
"$ADB" shell am force-stop "$PKG"
"$ADB" logcat -c
"$ADB" shell am start -n "$PKG/org.qtproject.qt.android.bindings.QtActivity" --es applicationArguments --selftest >/dev/null

exited=0
for _ in $(seq 1 90); do
  sleep 1
  if [ -z "$("$ADB" shell pidof "$PKG" | tr -d '\r')" ]; then exited=1; break; fi
done
LOG="$(mktemp)"
"$ADB" logcat -d > "$LOG"
echo "android-run-selftest: app exited by itself: $([ "$exited" = 1 ] && echo yes || echo NO)"
grep -E "Displayed $PKG|Qt +: qt started" "$LOG" | cut -c1-160 | sed 's/^/  | /' || true
# Qt logs QML load failures as "QQmlApplicationEngine failed to load component"; native crashes show as
# "Fatal signal" and Java ones as "FATAL EXCEPTION".
# A fatal signal in the app's own process fails the run wherever it happens, including after the app has
# finished its work and quit. (The emulator's own `android.hardwar...` UWB service aborts on every boot
# and is a different process.) See docs/wiki/mobile-build.md for the exit-time fault seen on Android 17.
app_crashes() { grep -E "Fatal signal.*\($PKG\)|FATAL EXCEPTION.*$PKG|Process: $PKG" "$LOG" || true; }
report_crash() {
  app_crashes | head -n 5 | cut -c1-220 | sed 's/^/  ! /'
  grep -E "main\(\) returned|Process $PKG .*has died|exited cleanly|exited with" "$LOG" | cut -c1-200 | tail -n 4 | sed 's/^/  . /'
}
if bad="$(grep -E "$PKG" "$LOG" | grep -E 'QQmlApplicationEngine failed|could not load|qml: |module .* not found')" && [ -n "$bad" ]; then
  echo "$bad" | head -n 10 | sed 's/^/  ! /'
  echo "android-run-selftest: FAIL" >&2; exit 1
fi
if [ -n "$(app_crashes)" ]; then
  report_crash
  echo "android-run-selftest: FAIL (crash in $PKG)" >&2; exit 1
fi
[ "$exited" = 1 ] || { echo "android-run-selftest: FAIL (app still running after 90 s: --selftest not honoured)" >&2; exit 1; }
echo "android-run-selftest: PASS (main.qml loaded and quit cleanly on $abi)"

# E2E_FIXTURE=<small h264 mp4>: the editor session imports it, edits and exports once per preset in
# E2E_PRESETS (default: the presets that need the five external codec libraries) on the device, then
# each output is pulled and probed with the host ffprobe (container and codec names only). Everything
# lives in the app's private directory, reached with run-as (the debug APK is debuggable).
if [ -n "${E2E_FIXTURE:-}" ]; then
  [ -f "$E2E_FIXTURE" ] || { echo "android-run-selftest: E2E_FIXTURE not a file: $E2E_FIXTURE" >&2; exit 2; }
  DATA=/data/data/$PKG/files
  as_app() { "$ADB" shell run-as "$PKG" "$@"; }
  as_app mkdir -p "$DATA"
  "$ADB" push "$E2E_FIXTURE" /data/local/tmp/e2e-media.mp4 >/dev/null
  as_app cp /data/local/tmp/e2e-media.mp4 "$DATA/e2e-media.mp4"
  ext_of() { case "$1" in mp4-h264) echo mp4 ;; webm-*) echo webm ;; *) echo "$1" ;; esac; }
  for preset in ${E2E_PRESETS:-mp4-h264 webm-vp9 webm-av1 mp3 ogg}; do
    out="$DATA/e2e-out-$preset.$(ext_of "$preset")"
    as_app rm -rf "$out" "$DATA/e2e-project-$preset"
    "$ADB" shell am force-stop "$PKG"
    "$ADB" logcat -c
    "$ADB" shell am start -n "$PKG/org.qtproject.qt.android.bindings.QtActivity" --es applicationArguments \
      "'--selftest-e2e --e2e-media=$DATA/e2e-media.mp4 --e2e-project=$DATA/e2e-project-$preset --e2e-output=$out --e2e-preset=$preset'" >/dev/null
    for _ in $(seq 1 300); do
      sleep 1
      [ -z "$("$ADB" shell pidof "$PKG" | tr -d '\r')" ] && break
    done
    "$ADB" logcat -d > "$LOG"
    if ! grep -q 'UITEST E2E PASS' "$LOG"; then
      grep -E 'UITEST' "$LOG" | tail -n 15 | cut -c1-220 | sed 's/^/  ! /'
      report_crash
      echo "android-run-selftest: FAIL (e2e $preset)" >&2; exit 1
    fi
    if [ -n "$(app_crashes)" ]; then
      report_crash
      echo "android-run-selftest: FAIL (e2e $preset: crash in $PKG after the PASS marker)" >&2; exit 1
    fi
    as_app cat "$out" > "/tmp/reframe-e2e-$preset.$(ext_of "$preset")"
    if command -v ffprobe >/dev/null; then
      echo "android-run-selftest: e2e $preset -> $(ffprobe -v error -show_entries stream=codec_name -of csv=p=0 "/tmp/reframe-e2e-$preset.$(ext_of "$preset")" | tr '\n' ' ')"
    fi
  done
  echo "android-run-selftest: PASS (the editor session exported every preset on the device)"
fi
