#!/usr/bin/env bash
# Packages with one library each. Needs the NDK, or gcc and readelf on Linux.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/qt-env.sh
bin="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/$ANDROID_NDK_HOST/bin"
cc="$bin/aarch64-linux-android$ANDROID_API_LEVEL-clang"
if ! [ -x "$cc" ]; then
  if [ "$(uname -s)" != Linux ] || ! command -v gcc readelf > /dev/null; then echo "skipped: no NDK"; exit 0; fi
  cc=gcc; export READELF=readelf
fi
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
echo 'int answer(void) { return 42; }' > "$tmp/a.c"

make() { # name, page size
  mkdir -p "$tmp/$1/lib/arm64-v8a"
  "$cc" -shared -fPIC -Wl,-z,max-page-size="$2" -o "$tmp/$1/lib/arm64-v8a/liba.so" "$tmp/a.c"
  (cd "$tmp/$1" && zip -qr "../$1.apk" lib)
}
expect() {
  local got=0
  scripts/check-android-pages.sh "$tmp/$2.apk" > "$tmp/out" 2>&1 || got=$?
  [ "$got" = "$1" ] || { echo "FAIL $2: exit $got, expected $1"; cat "$tmp/out"; exit 1; }
}
make large 16384
make small 4096
mkdir "$tmp/none" && touch "$tmp/none/readme" && (cd "$tmp/none" && zip -qr ../none.apk readme)
expect 0 large
expect 1 small
grep -q "liba.so is aligned to 4096" "$tmp/out"
expect 1 none
echo "PASS check-android-pages"
