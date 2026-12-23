#!/usr/bin/env bash
# Tests scripts/check-agreement.sh against the real list and seeded violations.
set -euo pipefail
cd "$(dirname "$0")/../.."

list=".github/agreements.txt"
passes() { printf '%s\n' "$@" | scripts/check-agreement.sh "$list" >/dev/null || { echo "should pass: $*"; exit 1; }; }
fails() { ! printf '%s\n' "$@" | scripts/check-agreement.sh "$list" >/dev/null || { echo "should fail: $*"; exit 1; }; }

passes "vidwadeseram"
passes "VidwAdeseram" "dependabot[bot]"
fails "someone-new"
fails "vidwadeseram" "someone-new"
fails "vidwadeseram" ""
fails "vidwadeser"
fails "#"
fails "owner"
fails ".*"
echo "check-agreement: ok"
