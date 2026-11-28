#!/usr/bin/env bash
# Installs ios/build/Debug-iphonesimulator/Reframe.app (scripts/ios-build.sh) on an iOS simulator, launches
# it with --selftest (main.qml loads, then Qt.quit()) and asserts a clean exit with no QML errors.
# The app is x86_64 (Qt's iOS kit has no arm64 simulator slice) and only runtimes up to iOS 18 run x86_64 on
# Apple silicon (the iOS 26 simulator is arm64-only), so this uses a dedicated "Reframe-x86_64" iPhone 16 on the
# iOS 18.x runtime, created on first use (Xcode > Settings > Components must offer iOS 18.x).
# Env: SIM_UDID (override the device), KEEP_SIM=1 leaves the simulator booted.
set -euo pipefail
cd "$(dirname "$0")/.."

APP=ios/build/Debug-iphonesimulator/Reframe.app
[ -d "$APP" ] || { echo "ios-run-selftest: missing $APP; run scripts/ios-build.sh first" >&2; exit 2; }
SIM_NAME=Reframe-x86_64
UDID="${SIM_UDID:-$(xcrun simctl list devices -j | jq -r --arg n "$SIM_NAME" '[.devices[][] | select(.name == $n)][0].udid // empty')}"
if [ -z "$UDID" ]; then
  RUNTIME="$(xcrun simctl list runtimes -j | jq -r '[.runtimes[] | select(.isAvailable and (.version | startswith("18.")))][0].identifier // empty')"
  [ -n "$RUNTIME" ] || { echo "ios-run-selftest: no iOS 18.x simulator runtime installed (x86_64 apps need it)" >&2; exit 2; }
  UDID="$(xcrun simctl create "$SIM_NAME" com.apple.CoreSimulator.SimDeviceType.iPhone-16 "$RUNTIME")"
fi

was_booted="$(xcrun simctl list devices -j | jq -r --arg u "$UDID" '[.devices[][] | select(.udid == $u)][0].state')"
xcrun simctl bootstatus "$UDID" -b >/dev/null
cleanup() { [ "${KEEP_SIM:-0}" = 1 ] || [ "$was_booted" = Booted ] || xcrun simctl shutdown "$UDID" || true; }
trap cleanup EXIT

xcrun simctl uninstall "$UDID" org.reframe.app >/dev/null 2>&1 || true
xcrun simctl install "$UDID" "$APP"
LOG="$(mktemp)"
# --console attaches the app's stdout/stderr and returns when the app exits; the exit code is the app's.
set +e
perl -e 'alarm 120; exec @ARGV' xcrun simctl launch --console "$UDID" org.reframe.app --selftest >"$LOG" 2>&1
code=$?
set -e
echo "ios-run-selftest: simulator $UDID, exit code $code"
sed 's/^/  | /' "$LOG" | tail -n 20
if [ "$code" -ne 0 ] || grep -qE 'qml:|Error|could not load' "$LOG"; then
  echo "ios-run-selftest: FAIL" >&2; exit 1
fi
echo "ios-run-selftest: PASS (main.qml loaded and quit cleanly)"
