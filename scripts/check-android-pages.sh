#!/usr/bin/env bash
# Fails unless every 64-bit library in an Android package (.apk or .aab) can be loaded on a device with memory
# pages of 16 KB. Google Play refuses the package otherwise.
#   scripts/check-android-pages.sh <package>
# https://developer.android.com/guide/practices/page-sizes
set -euo pipefail
readonly PAGE=16384
package="${1:?package}"
source "$(dirname "$0")/qt-env.sh"
readelf="${READELF:-$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/$ANDROID_NDK_HOST/bin/llvm-readelf}"
command -v "$readelf" > /dev/null || { echo "check-android-pages: no readelf at $readelf (set READELF)" >&2; exit 2; }
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
unzip -q "$package" '*.so' -d "$tmp" || { echo "check-android-pages: no libraries in $package" >&2; exit 1; }
count=0 bad=0
while IFS= read -r -d '' library; do
  count=$((count + 1))
  # The last column of a LOAD line is its alignment.
  while read -r align; do
    if [ $((align)) -lt "$PAGE" ]; then
      echo "check-android-pages: ${library#"$tmp"/} is aligned to $((align)) bytes, not to $PAGE" >&2
      bad=1
      break
    fi
  done < <("$readelf" -lW "$library" | awk '$1 == "LOAD" { print $NF }')
done < <(find "$tmp" -name '*.so' \( -path '*/arm64-v8a/*' -o -path '*/x86_64/*' \) -print0)
[ "$count" -gt 0 ] || { echo "check-android-pages: no 64-bit libraries in $package" >&2; exit 1; }
[ "$bad" -eq 0 ] || exit 1
echo "check-android-pages: PASS $package ($count libraries)"
