#!/usr/bin/env bash
# Decides which heavy CI jobs a change needs. Reads changed file names, one per line, and prints
# `core=true|false` (everything but the Qt app) and `app=true|false` (the Qt app).
# When unsure it answers true: only files that no test or build reads may be skipped.
set -euo pipefail

core=false
app=false
while IFS= read -r file || [ -n "$file" ]; do
  case "$file" in
    "") ;;
    # Tests compare these two pages with the code.
    docs/wiki/fx-crate.md) core=true ;;
    DESIGN.md) app=true ;;
    docs/* | *.md | LICENSE | .github/ISSUE_TEMPLATE/* | .github/agreements.txt | .github/dependabot.yml) ;;
    # Only packaging and the nightly mobile builds read these; scripts/tests/ runs on every change.
    scripts/* | android/* | ios/*) ;;
    # Nothing depends on the app crate.
    crates/app/*) app=true ;;
    *) core=true app=true ;;
  esac
done
echo "core=$core"
echo "app=$app"
