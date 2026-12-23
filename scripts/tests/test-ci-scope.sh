#!/usr/bin/env bash
# Tests scripts/ci-scope.sh.
set -euo pipefail
cd "$(dirname "$0")/../.."

expect() {
  local want="$1"
  shift
  local got
  got="$(printf '%s\n' "$@" | scripts/ci-scope.sh | tr '\n' ' ')"
  [ "$got" = "$want " ] || { echo "$*: expected '$want', got '$got'"; exit 1; }
}

expect "core=false app=false" "CHANGELOG.md" "docs/wiki/roadmap.md" "LICENSE"
expect "core=false app=false" "scripts/package-linux.sh"
expect "core=false app=true" "crates/app/qml/main.qml"
expect "core=false app=true" "crates/app/src/editor.rs" "README.md"
expect "core=false app=true" "DESIGN.md"
expect "core=true app=false" "docs/wiki/fx-crate.md"
expect "core=true app=true" "crates/core/src/op.rs"
expect "core=true app=true" "crates/app/qml/main.qml" "crates/render/src/lib.rs"
expect "core=true app=true" ".github/workflows/ci.yml"
expect "core=true app=true" "Cargo.lock"
expect "core=true app=true" "vendor/ffmpeg.toml"
expect "core=true app=true" "some/new/thing"
echo "ci-scope: ok"
