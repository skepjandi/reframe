#!/usr/bin/env bash
# Collects every text of the interface into crates/app/i18n/<code>.ts and compiles the catalogues the app
# loads (<code>.qm). To add a language: scripts/update-translations.sh pt-BR
# Needs lupdate and lrelease of Qt (Homebrew's qt, or `aqt install-qt` with the module qttools).
# How to translate: docs/wiki/translations.md
set -euo pipefail
cd "$(dirname "$0")/../crates/app"
bin="$("${QMAKE:-qmake}" -query QT_HOST_BINS)"
[ -x "$bin/lupdate" ] || bin="$(dirname "$(command -v lupdate)")"

# lupdate reads QML and C++, so the texts from Rust are handed to it as C++.
listed="$(mktemp -d)"
trap 'rm -rf "$listed"' EXIT
{
  echo 'static const char *texts[] = {'
  sed 's/\\/\\\\/g; s/"/\\"/g; s/.*/QT_TRANSLATE_NOOP("Rust", "&"),/' i18n/names.txt i18n/messages.txt
  echo '};'
} > "$listed/rust.cpp"

for code in $(ls i18n/*.ts 2>/dev/null | sed 's|i18n/||; s|\.ts$||') "$@"; do
  "$bin/lupdate" -silent -no-obsolete -locations none -source-language en -target-language "$code" \
    $(ls qml/*.qml | grep -v '/Test\|Gallery\|SelfTest') "$listed/rust.cpp" -ts "i18n/$code.ts"
  "$bin/lrelease" -silent -removeidentical "i18n/$code.ts" -qm "i18n/$code.qm"
  echo "$code: $(grep -c 'type="unfinished"' "i18n/$code.ts" || true) texts without a checked translation"
done
