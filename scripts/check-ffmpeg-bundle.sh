#!/usr/bin/env bash
# Fails (exit 1) unless an app bundle ships the vendored LGPL FFmpeg the way invariant 7
# (AGENTS.md, docs/wiki/media-crate.md) requires: dynamically linked, uniquely named with the
# `-reframe` suffix, embedded in the bundle — never statically linked, never a system or
# Homebrew build (the machine's Homebrew FFmpeg is GPL). Checks, on the executable's load
# commands and the bundle contents:
#   1. <bundle>/Frameworks (or Contents/Frameworks) holds every libav*/libsw*-reframe library:
#      iOS as a <name>.framework bundle (iOS does not support standalone third-party .dylib files,
#      Apple "Placing content in a bundle") with an Info.plist naming its executable, macOS as a
#      .dylib;
#   2. the executable references them all through @rpath install names (an absolute path would
#      break relocation; a missing one means FFmpeg was not linked);
#   3. no unsuffixed or absolute-path libav/libsw dependency (system/Homebrew FFmpeg leak);
#   4. the executable carries the LC_RPATH the install names resolve against, and no absolute
#      build-machine path;
#   5. iOS only: no standalone .dylib anywhere in the bundle, and each framework's own FFmpeg
#      dependencies are framework install names.
# Usage: scripts/check-ffmpeg-bundle.sh <app-bundle>
set -euo pipefail

EXPECTED_LIBS="libavcodec libavdevice libavfilter libavformat libavutil libswresample libswscale"

if [ "$#" -ne 1 ] || [ ! -d "$1" ]; then
  echo "usage: $0 <app-bundle>" >&2
  exit 2
fi
APP="$1"
if [ -x "$APP/Reframe" ]; then
  EXE="$APP/Reframe"; FW="$APP/Frameworks"; PLATFORM=ios
elif [ -x "$APP/Contents/MacOS/Reframe" ]; then
  EXE="$APP/Contents/MacOS/Reframe"; FW="$APP/Contents/Frameworks"; PLATFORM=macos
else
  echo "check-ffmpeg-bundle: no Reframe executable in $APP" >&2
  exit 2
fi

status=0
for lib in $EXPECTED_LIBS; do
  if [ "$PLATFORM" = ios ]; then
    fw="$FW/$lib-reframe.framework"
    if [ ! -f "$fw/$lib-reframe" ] || [ ! -f "$fw/Info.plist" ]; then
      echo "check-ffmpeg-bundle: $FW is missing the $lib-reframe.framework (binary and Info.plist)" >&2
      status=1
    elif [ "$(plutil -extract CFBundleExecutable raw "$fw/Info.plist" 2>/dev/null)" != "$lib-reframe" ]; then
      echo "check-ffmpeg-bundle: $fw/Info.plist CFBundleExecutable is not $lib-reframe" >&2
      status=1
    fi
  elif ! ls "$FW/$lib-reframe."*.dylib >/dev/null 2>&1; then
    echo "check-ffmpeg-bundle: $FW is missing the $lib-reframe dylib" >&2
    status=1
  fi
done

if [ "$PLATFORM" = ios ]; then
  loose="$(find "$APP" -name '*.dylib' -not -path '*/_CodeSignature/*' 2>/dev/null || true)"
  if [ -n "$loose" ]; then
    echo "check-ffmpeg-bundle: standalone .dylib files are not allowed in an iOS app (wrap them in frameworks):" >&2
    printf '%s\n' "$loose" | sed 's/^/  /' >&2
    status=1
  fi
  for fwbin in "$FW"/lib*-reframe.framework/lib*-reframe; do
    [ -f "$fwbin" ] || continue
    inner="$(otool -L "$fwbin" | tail -n +2 | grep -E 'lib(av|sw)[a-z]*-reframe' | grep -vE '^\s*@rpath/lib(av|sw)[a-z]*-reframe\.framework/lib(av|sw)[a-z]*-reframe ' || true)"
    if [ -n "$inner" ]; then
      echo "check-ffmpeg-bundle: $(basename "$fwbin") depends on FFmpeg outside a framework install name:" >&2
      printf '%s\n' "$inner" | sed 's/^/  /' >&2
      status=1
    fi
  done
  PATTERN='^\s*@rpath/lib(av|sw)[a-z]*-reframe\.framework/lib(av|sw)[a-z]*-reframe '
else
  PATTERN='^\s*@rpath/lib(av|sw)[a-z]*-reframe\.[0-9]+\.dylib'
fi

deps="$(otool -L "$EXE")"
ffmpeg_deps="$(printf '%s\n' "$deps" | grep -E 'lib(av|sw)[a-z]*-reframe' || true)"
if [ -z "$ffmpeg_deps" ]; then
  echo "check-ffmpeg-bundle: the executable does not link the -reframe FFmpeg libraries" >&2
  status=1
fi
bad="$(printf '%s\n' "$ffmpeg_deps" | grep -vE "$PATTERN" || true)"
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
rpaths="$(otool -l "$EXE" | awk '/LC_RPATH/{f=1} f&&/ path /{print $2; f=0}')"
if ! printf '%s\n' "$rpaths" | grep -qE '^@executable_path(/\.\.)?/Frameworks$'; then
  echo "check-ffmpeg-bundle: the executable has no @executable_path/Frameworks rpath" >&2
  status=1
fi
if [ "$PLATFORM" = ios ] && printf '%s\n' "$rpaths" | grep -q '^/'; then
  echo "check-ffmpeg-bundle: the iOS executable carries an absolute build-machine LC_RPATH:" >&2
  printf '%s\n' "$rpaths" | grep '^/' | sed 's/^/  /' >&2
  status=1
fi

if [ "$status" -eq 0 ]; then
  echo "check-ffmpeg-bundle: OK $(printf '%s\n' "$ffmpeg_deps" | grep -c '@rpath') FFmpeg libraries via @rpath ($PLATFORM)"
fi
exit "$status"
