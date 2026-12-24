#!/usr/bin/env bash
# Fails unless an Android package (.apk or .aab) asks for INTERNET and no other permission of the system.
#   scripts/check-android-permissions.sh <package>
set -euo pipefail
case "${1:?package}" in
  *.aab) manifest=base/manifest/AndroidManifest.xml ;;
  *) manifest=AndroidManifest.xml ;;
esac
# The manifest is binary: names are UTF-8 in a bundle, and UTF-16 or UTF-8 in an APK.
found="$(unzip -p "$1" "$manifest" | tr -d '\000' | LC_ALL=C grep -aoE 'android\.permission\.[A-Z_]+' | sort -u || true)"
[ "$found" = "android.permission.INTERNET" ] || { echo "check-android-permissions: $1 asks for: ${found:-nothing}" >&2; exit 1; }
echo "check-android-permissions: PASS $1"
