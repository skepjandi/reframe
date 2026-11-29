#!/usr/bin/env bash
# Fails (exit 1) unless an app bundle ships the vendored LGPL FFmpeg the way invariant 7
# (AGENTS.md, docs/wiki/media-crate.md) requires: dynamically linked, uniquely named with the
# `-reframe` suffix, embedded in the bundle — never statically linked, never a system or
# Homebrew build (the machine's Homebrew FFmpeg is GPL). Checks, on the executable's load
# commands and the bundle contents:
#   1. <bundle>/Frameworks (or Contents/Frameworks) holds every libav*/libsw*-reframe dylib;
#   2. the executable references them all through @rpath install names (an absolute path would
#      break relocation; a missing one means FFmpeg was not linked);
#   3. no unsuffixed or absolute-path libav/libsw dependency (system/Homebrew FFmpeg leak);
#   4. the executable carries the LC_RPATH the install names resolve against.
# Usage: scripts/check-ffmpeg-bundle.sh <app-bundle>
set -euo pipefail

EXPECTED_LIBS="libavcodec libavdevice libavfilter libavformat libavutil libswresample libswscale"

if [ "$#" -ne 1 ] || [ ! -d "$1" ]; then
  echo "usage: $0 <app-bundle>" >&2
  exit 2
fi
APP="$1"
if [ -x "$APP/Reframe" ]; then
  EXE="$APP/Reframe"; FW="$APP/Frameworks"          # iOS bundle layout
elif [ -x "$APP/Contents/MacOS/Reframe" ]; then
  EXE="$APP/Contents/MacOS/Reframe"; FW="$APP/Contents/Frameworks"   # macOS bundle layout
else
  echo "check-ffmpeg-bundle: no Reframe executable in $APP" >&2
  exit 2
fi

status=0
for lib in $EXPECTED_LIBS; do
  if ! ls "$FW/$lib-reframe."*.dylib >/dev/null 2>&1; then
    echo "check-ffmpeg-bundle: $FW is missing the $lib-reframe dylib" >&2
    status=1
  fi
done

deps="$(otool -L "$EXE")"
ffmpeg_deps="$(printf '%s\n' "$deps" | grep -E 'lib(av|sw)[a-z]*-reframe' || true)"
if [ -z "$ffmpeg_deps" ]; then
  echo "check-ffmpeg-bundle: the executable does not link the -reframe FFmpeg dylibs" >&2
  status=1
fi
bad="$(printf '%s\n' "$ffmpeg_deps" | grep -vE '^\s*@rpath/lib(av|sw)[a-z]*-reframe\.[0-9]+\.dylib' || true)"
if [ -n "$bad" ]; then
  echo "check-ffmpeg-bundle: FFmpeg dependency outside the bundle (@rpath only is allowed):" >&2
  printf '%s\n' "$bad" | sed 's/^/  /' >&2
  status=1
fi
leak="$(printf '%s\n' "$deps" | grep -E '/(opt/homebrew|usr/local|vendor)/.*lib(av|sw)' || true)"
if [ -n "$leak" ]; then
  echo "check-ffmpeg-bundle: absolute-path or Homebrew FFmpeg dependency:" >&2
  printf '%s\n' "$leak" | sed 's/^/  /' >&2
  status=1
fi
if ! otool -l "$EXE" | grep -A2 'LC_RPATH' | grep -qE '@executable_path(/../)?/Frameworks'; then
  echo "check-ffmpeg-bundle: the executable has no @executable_path/Frameworks rpath" >&2
  status=1
fi

if [ "$status" -eq 0 ]; then
  echo "check-ffmpeg-bundle: OK $(printf '%s\n' "$ffmpeg_deps" | grep -c '@rpath') dylibs via @rpath"
fi
exit "$status"
