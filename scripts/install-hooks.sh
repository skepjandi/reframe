#!/usr/bin/env bash
# Points this clone (and its worktrees) at the versioned hooks in .githooks/.
set -euo pipefail
cd "$(dirname "$0")/.."
git config core.hooksPath .githooks
chmod +x .githooks/pre-commit
echo "install-hooks: core.hooksPath = .githooks"
