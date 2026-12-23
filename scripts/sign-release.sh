#!/usr/bin/env bash
# Signs a draft release on the owner's computer and publishes it (docs/wiki/store-release.md#signing-a-release).
#
#   REFRAME_RELEASE_KEY=<private key file> scripts/sign-release.sh 1.2.0
#
# release.yml builds the packages and leaves a draft. This script downloads them, checks that GitHub built every
# one of them from this repository (build provenance) and that they match SHA256SUMS.txt, signs that file with the
# owner's key, uploads the signature and only then publishes. Installed apps refuse a release without it.
# Needs: gh (signed in as someone who can publish), sha256sum or shasum, Rust.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."

fail() { echo "sign-release: $*" >&2; exit 1; }

version="${1:-}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "usage: REFRAME_RELEASE_KEY=<file> $0 <MAJOR.MINOR.PATCH>"
key="${REFRAME_RELEASE_KEY:-}"
[ -f "$key" ] || fail "set REFRAME_RELEASE_KEY to the private key file"
tag="v$version"
repo="skepjandi/reframe"

[ "$(gh release view "$tag" -R "$repo" --json isDraft --jq .isDraft)" = true ] \
  || fail "$tag is not a draft release"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
gh release download "$tag" -R "$repo" --dir "$work"
[ -f "$work/SHA256SUMS.txt" ] || fail "$tag has no SHA256SUMS.txt"

sums() { if command -v sha256sum > /dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
(cd "$work" && sums --check SHA256SUMS.txt)
for file in "$work"/Reframe-*; do
  name="$(basename "$file")"
  grep -qE "^[0-9a-f]{64} [ *]$name\$" "$work/SHA256SUMS.txt" || fail "$name is not in SHA256SUMS.txt"
  gh attestation verify "$file" --repo "$repo" --signer-workflow "$repo/.github/workflows/release.yml" \
    --source-ref "refs/tags/$tag"
done

cargo xtask release-key sign --key "$key" "$version" "$work/SHA256SUMS.txt"
gh release upload "$tag" -R "$repo" "$work/SHA256SUMS.txt.sig" --clobber
gh release edit "$tag" -R "$repo" --draft=false --latest
echo "sign-release: $tag is signed and published"
