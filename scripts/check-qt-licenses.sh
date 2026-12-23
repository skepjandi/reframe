#!/usr/bin/env bash
# Fails (exit 1) if a bundle, directory, archive (.apk/.aab/.zip/.jar) or file list contains a
# Qt module that is offered under GPLv3 ONLY (docs/wiki/qt-shell.md#licensing, AGENTS.md invariant 11).
# Matching is on path names, case-insensitive: libraries, frameworks, QML modules and plug-ins all carry
# the module name.
# Usage: scripts/check-qt-licenses.sh [--delete] <dir|archive> [...]
#   --delete  first removes banned files and directories from directory targets (what the packaging
#             scripts do after macdeployqt/windeployqt/androiddeployqt), then checks; archives cannot be edited.
set -euo pipefail

# One extended-regex alternative per banned module, written the way the names appear in file names
# (Qt6Quick3D, libQt6Graphs_arm64-v8a.so, qtquicktimelineplugin, QtVirtualKeyboard.framework, ...).
BANNED_PATTERN='canvaspainter|coap|qt[0-9]*graphs|qtgraphs|grpc|httpserver|lottie|mqtt|networkauth|qmlcompiler|quick3d|quicktimeline|virtualkeyboard|waylandcompositor'

delete=0
if [ "${1:-}" = "--delete" ]; then
  delete=1
  shift
fi
if [ "$#" -eq 0 ]; then
  echo "usage: $0 [--delete] <dir|archive> [...]" >&2
  exit 2
fi

delete_banned() {
  local root="$1"
  # -depth lists children first so a banned directory is removed after its contents; the match is on the
  # name below the root only (the root's own path is never matched).
  (cd "$root" && find . -mindepth 1 -depth -print0 | while IFS= read -r -d '' path; do
    if { [ -e "$path" ] || [ -L "$path" ]; } && printf '%s\n' "${path#./}" | grep -qiE "$BANNED_PATTERN"; then
      echo "check-qt-licenses: removing ${path#./}"
      rm -rf -- "$path"
    fi
  done)
}

list_paths() {
  local target="$1"
  if [ -d "$target" ]; then
    find "$target" -print
  elif [ -f "$target" ]; then
    case "$target" in
      *.apk | *.aab | *.zip | *.jar) unzip -Z1 "$target" ;;
      *) printf '%s\n' "$target" ;;
    esac
  else
    echo "check-qt-licenses: no such path: $target" >&2
    return 2
  fi
}

status=0
for target in "$@"; do
  if [ "$delete" -eq 1 ] && [ -d "$target" ]; then delete_banned "$target"; fi
  paths="$(list_paths "$target")" || exit 2
  # Only the final path components matter; a parent directory called e.g. "grpc-tools" outside the
  # bundle must not trigger, so match on the part below the scanned root.
  if [ -d "$target" ]; then
    paths="$(printf '%s\n' "$paths" | sed "s|^${target%/}/\{0,1\}||")"
  fi
  hits="$(printf '%s\n' "$paths" | grep -iE "$BANNED_PATTERN" || true)"
  if [ -n "$hits" ]; then
    echo "check-qt-licenses: GPL-only Qt module found in $target:" >&2
    printf '%s\n' "$hits" | head -n 20 | sed 's/^/  /' >&2
    status=1
  else
    echo "check-qt-licenses: OK $target"
  fi
done
exit "$status"
