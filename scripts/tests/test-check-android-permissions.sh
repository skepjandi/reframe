#!/usr/bin/env bash
# Packages made with the Android SDK: only what a package asks for counts. Skipped without the SDK.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/qt-env.sh
aapt2="$(ls "$ANDROID_SDK_ROOT"/build-tools/*/aapt2 2>/dev/null | sort -V | tail -n 1 || true)"
platform="$(ls "$ANDROID_SDK_ROOT"/platforms/android-*/android.jar 2>/dev/null | sort -V | tail -n 1 || true)"
if [ -z "$aapt2" ] || [ -z "$platform" ]; then echo "skipped: no Android SDK"; exit 0; fi
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT

# make <name> <permissions...>: an APK and a bundle that ask for them. Both have a receiver only the system may call.
make() {
  local name="$1" uses="" permission; shift
  for permission in "$@"; do uses+="<uses-permission android:name=\"android.permission.$permission\"/>"; done
  cat > "$tmp/AndroidManifest.xml" <<XML
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="org.example.test">$uses
<application><receiver android:name="a.Receiver" android:exported="true" android:permission="android.permission.DUMP"/></application></manifest>
XML
  "$aapt2" link --manifest "$tmp/AndroidManifest.xml" -I "$platform" -o "$tmp/$name.apk"
  "$aapt2" link --proto-format --manifest "$tmp/AndroidManifest.xml" -I "$platform" -o "$tmp/proto.apk"
  rm -rf "$tmp/base"; mkdir -p "$tmp/base/manifest"
  unzip -q "$tmp/proto.apk" -d "$tmp/base"
  mv "$tmp/base/AndroidManifest.xml" "$tmp/base/manifest/"
  (cd "$tmp" && zip -qr "$name.aab" base)
}
expect() {
  local want="$1" package="$2" got=0
  scripts/check-android-permissions.sh "$tmp/$package" > "$tmp/out" 2>&1 || got=$?
  [ "$got" = "$want" ] || { echo "FAIL $package: exit $got, expected $want"; cat "$tmp/out"; exit 1; }
}
ours=(INTERNET FOREGROUND_SERVICE FOREGROUND_SERVICE_DATA_SYNC FOREGROUND_SERVICE_MEDIA_PROCESSING POST_NOTIFICATIONS)
make good "${ours[@]}"
make none
make less INTERNET
make more "${ours[@]}" CAMERA
for kind in apk aab; do
  expect 0 "good.$kind"
  expect 1 "none.$kind"
  expect 1 "less.$kind"
  expect 1 "more.$kind"
  grep -q CAMERA "$tmp/out"
  if grep -q DUMP "$tmp/out"; then echo "FAIL: a protected receiver counts as a request"; exit 1; fi
done
echo "PASS check-android-permissions"
