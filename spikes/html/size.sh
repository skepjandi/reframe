#!/usr/bin/env bash
# What Blitz weighs: the trial against the same program without it. size.sh [--target <triple>]
set -euo pipefail
folder=target/${2:+$2/}release
weigh() {
  for name in html-trial baseline; do
    file=$folder/$name; [ -f "$file" ] || file=$file.exe
    printf '%s %s: %s bytes, %s packed\n' "$1" "$name" "$(wc -c < "$file" | tr -d ' ')" "$(gzip -9 -c "$file" | wc -c | tr -d ' ')"
  done
}
cargo build --release --locked --workspace "$@"
weigh plain
cp "$folder"/html-trial* "${TMPDIR:-/tmp}/"
CARGO_PROFILE_RELEASE_LTO=true CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_PANIC=abort cargo build --release --locked --workspace "$@"
weigh small
