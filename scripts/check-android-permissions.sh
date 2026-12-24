#!/usr/bin/env bash
# Fails unless an Android package (.apk or .aab) asks for exactly the permissions of the system listed below.
#   scripts/check-android-permissions.sh <package>
# Android's own aapt2 reads the manifest. Names alone do not tell: a library also names a permission to say
# who may call it, for example android.permission.DUMP, which only the system has.
set -euo pipefail
# INTERNET is for the AI provider the user sets up and for models they confirm. The rest lets an export or the
# agent go on while another app is open, and shows it (docs/wiki/background-work.md).
allowed="$(printf 'android.permission.%s\n' FOREGROUND_SERVICE FOREGROUND_SERVICE_DATA_SYNC \
  FOREGROUND_SERVICE_MEDIA_PROCESSING INTERNET POST_NOTIFICATIONS)"
package="${1:?package}"
source "$(dirname "$0")/qt-env.sh"
aapt2="$(ls "$ANDROID_SDK_ROOT"/build-tools/*/aapt2 2>/dev/null | sort -V | tail -n 1)"
[ -n "$aapt2" ] || { echo "check-android-permissions: no aapt2 in $ANDROID_SDK_ROOT/build-tools" >&2; exit 2; }
if [[ "$package" == *.aab ]]; then
  # A bundle keeps the parts of its base in a folder. At the top level they are a package that aapt2 reads.
  tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
  unzip -q "$package" base/manifest/AndroidManifest.xml base/resources.pb -d "$tmp"
  (cd "$tmp" && mv base/manifest/AndroidManifest.xml base/resources.pb . && zip -q base.apk AndroidManifest.xml resources.pb)
  package="$tmp/base.apk"
fi
asked="$("$aapt2" dump permissions "$package")"
found="$(sed -nE "s/^uses-permission[^:]*: name='(android\.[^']*)'.*/\1/p" <<<"$asked" | LC_ALL=C sort -u)"
[ "$found" = "$allowed" ] || { echo "check-android-permissions: $1 asks for: ${found:-nothing}" >&2; exit 1; }
echo "check-android-permissions: PASS $1"
