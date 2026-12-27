#!/usr/bin/env bash
# For the second round: fonts with emoji and signs, and the same letters on every platform.
set -euo pipefail
mkdir -p fonts && cp ../../assets/fonts/*.ttf fonts/
from=https://raw.githubusercontent.com/google/fonts/d50d12f162efc7bde4ce60f64b03949c56c9f317/ofl
curl -sSfL -o fonts/NotoColorEmoji.ttf "$from/notocoloremoji/NotoColorEmoji-Regular.ttf"
curl -sSfL -o fonts/NotoSansSymbols2.ttf "$from/notosanssymbols2/NotoSansSymbols2-Regular.ttf"
# The renderer places letters like CoreGraphics on Apple's systems and like Skia elsewhere. This is a
# trial, so the copy of the runner is changed; the app would need a switch upstream or a fork.
cargo fetch --locked
file=$(ls "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/anyrender_vello_cpu-0.20.0/src/scene.rs)
grep -q 'if cfg!(any(target_os = "macos", target_os = "ios")) {' "$file"
sed -i.bak 's/if cfg!(any(target_os = "macos", target_os = "ios")) {/if cfg!(any()) {/' "$file"
grep -q 'if cfg!(any()) {' "$file"
