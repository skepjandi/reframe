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
PKG=org.reframe.app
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
if bad="$(grep -E "$PKG" "$LOG" | grep -E 'FATAL EXCEPTION|Fatal signal|QQmlApplicationEngine failed|could not load|qml: |module .* not found' )" && [ -n "$bad" ]; then
  echo "$bad" | head -n 10 | sed 's/^/  ! /'
  echo "android-run-selftest: FAIL" >&2; exit 1
fi
if grep -E 'Fatal signal|FATAL EXCEPTION' "$LOG" | grep -vq 'android.hardwar'; then
  grep -E 'Fatal signal|FATAL EXCEPTION' "$LOG" | grep -v 'android.hardwar' | head -n 5 | sed 's/^/  ! /'
  echo "android-run-selftest: FAIL (crash)" >&2; exit 1
fi
[ "$exited" = 1 ] || { echo "android-run-selftest: FAIL (app still running after 90 s: --selftest not honoured)" >&2; exit 1; }
echo "android-run-selftest: PASS (main.qml loaded and quit cleanly on $abi)"
