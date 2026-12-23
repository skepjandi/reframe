#!/usr/bin/env bash
# Fails when anyone who wrote a pull request is not listed in .github/agreements.txt.
# Usage: check-agreement.sh <agreements file> < logins   (one login per line; an empty line is a commit
# that GitHub cannot match to an account)
set -euo pipefail

agreements="$1"
missing=0
while IFS= read -r login || [ -n "$login" ]; do
  if [ -z "$login" ]; then
    echo "A commit's author is not a GitHub account, so its agreement cannot be checked."
    missing=1
  elif ! awk -v login="$login" \
    '!/^#/ && NF >= 2 && tolower($1) == tolower(login) { found = 1 } END { exit !found }' "$agreements"; then
    echo "$login has not accepted the contributor agreement."
    missing=1
  fi
done < <(sort -u)

if [ "$missing" -ne 0 ]; then
  echo "This pull request cannot be merged yet. See CONTRIBUTING.md#license."
  exit 1
fi
echo "Everyone who wrote this pull request is covered."
