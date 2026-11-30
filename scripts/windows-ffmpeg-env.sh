#!/usr/bin/env bash
# Sourced by scripts/package-windows.sh and the Windows editor CI job: points rusty_ffmpeg at the vendored
# LGPL FFmpeg that `cargo xtask ffmpeg --target x86_64-pc-windows-msvc` built (MinGW-w64 under MSYS2).
# Needs FFMPEG_PREFIX (the vendor/ffmpeg/<target> folder). Exports FFMPEG_LIBS_DIR, FFMPEG_INCLUDE_DIR
# and FFMPEG_LINK_MODE.
: "${FFMPEG_PREFIX:?set FFMPEG_PREFIX to vendor/ffmpeg/<target>}"
# rusty_ffmpeg links `avcodec.lib` and friends. The pinned build is suffixed (`-reframe`), so expose each
# import library under the name the linker asks for; it still points at the suffixed DLL.
IMPORTS="$FFMPEG_PREFIX/msvc-lib"
rm -rf "$IMPORTS"
mkdir -p "$IMPORTS"
for name in avcodec avdevice avfilter avformat avutil swresample swscale; do
  src=""
  for candidate in "$FFMPEG_PREFIX/lib/$name-reframe.lib" "$FFMPEG_PREFIX/lib/lib$name-reframe.dll.a"; do
    if [ -f "$candidate" ]; then src="$candidate"; break; fi
  done
  if [ -z "$src" ]; then
    echo "windows-ffmpeg-env: no import library for $name in $FFMPEG_PREFIX/lib:" >&2
    ls "$FFMPEG_PREFIX/lib" >&2 || true
    return 1 2>/dev/null || exit 1
  fi
  cp "$src" "$IMPORTS/$name.lib"
done
export FFMPEG_LIBS_DIR="$(cygpath -m "$IMPORTS")"
export FFMPEG_INCLUDE_DIR="$(cygpath -m "$FFMPEG_PREFIX/include")"
export FFMPEG_LINK_MODE=dynamic
