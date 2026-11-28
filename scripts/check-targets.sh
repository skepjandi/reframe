#!/usr/bin/env bash
# Cross-target `cargo check` of the Qt-free crates (the workspace default-members).
# `cargo check` does not link, so no cross linker or target SDK is needed for pure-Rust crates.
# Usage: scripts/check-targets.sh [target ...]   (default: every installed Rust target below)
set -euo pipefail
cd "$(dirname "$0")/.."

ALL_TARGETS=(
  aarch64-apple-darwin
  x86_64-apple-darwin
  aarch64-apple-ios
  aarch64-apple-ios-sim
  x86_64-apple-ios
  aarch64-linux-android
  armv7-linux-androideabi
  i686-linux-android
  x86_64-linux-android
  x86_64-unknown-linux-gnu
  x86_64-pc-windows-msvc
)
if [ "$#" -gt 0 ]; then TARGETS=("$@"); else TARGETS=("${ALL_TARGETS[@]}"); fi

installed="$(rustup target list --installed)"
fail=0
printf '%-28s %s\n' TARGET RESULT
for t in "${TARGETS[@]}"; do
  if ! grep -qx "$t" <<<"$installed"; then
    printf '%-28s %s\n' "$t" "SKIP (rustup target add $t)"
    continue
  fi
  if log="$(cargo check --target "$t" --all-targets --locked 2>&1)"; then
    printf '%-28s %s\n' "$t" PASS
  else
    printf '%-28s %s\n' "$t" FAIL
    printf '%s\n' "$log" | tail -n 25
    fail=1
  fi
done
exit "$fail"
