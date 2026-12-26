#!/usr/bin/env bash
# check-cpu-baseline.sh [release folder]: fails when whisper.cpp (ggml) was compiled for more than the processors
# Reframe supports. It has no choice at run time, so one instruction too many ends the app (#290), and a test on the
# build machine cannot show it: that machine has the instruction.
#   x86_64  AVX2, FMA, F16C and BMI2; no AVX-512, AVX-VNNI or AMX
#   arm64   Apple M1; no i8mm, bf16, SVE or SME
# Needs objdump. OBJDUMP names another one.
set -euo pipefail
cd "$(dirname "$0")/.."

release="${1:-${CARGO_TARGET_DIR:-target}/release}"
objdump="${OBJDUMP:-}"
if [ -z "$objdump" ]; then
  for candidate in objdump llvm-objdump "/c/Program Files/LLVM/bin/llvm-objdump.exe"; do
    if command -v "$candidate" > /dev/null; then objdump="$candidate"; break; fi
  done
fi
[ -n "$objdump" ] || { echo "check-cpu-baseline: objdump not found (set OBJDUMP)" >&2; exit 1; }

x86='zmm[0-9]|[xy]mm(1[6-9]|2[0-9]|3[01])|vpdp(bus|wss)|[[:space:]](tdp|tileload)'
arm='[[:space:]](s|u|us)mmla([^a-z]|$)|[[:space:]]bf(dot|mmla|mlal)|[[:space:]]z[0-9]+\.[bhsd]|smstart'
listing="$(mktemp)"; trap 'rm -f "$listing"' EXIT
checked=0
while IFS= read -r -d '' library; do
  "$objdump" -d "$library" > "$listing"
  if grep -qE 'ggml_vec_dot' "$listing"; then checked=$((checked + 1)); fi
  if grep -m 3 -E "$x86|$arm" "$listing"; then
    echo "check-cpu-baseline: $library needs a newer processor than Reframe supports." >&2
    echo "GGML_NATIVE has to be OFF (.cargo/config.toml). If it is, the build is an old one: cargo clean --release -p whisper-rs-sys" >&2
    exit 1
  fi
done < <(find "$release/build" -path '*whisper-rs-sys*/out/lib*/*' -type f \( -name '*ggml*.a' -o -name '*ggml*.lib' -o -name '*whisper.a' -o -name 'whisper.lib' \) -print0)
[ "$checked" -gt 0 ] || { echo "check-cpu-baseline: no code of ggml under $release/build" >&2; exit 1; }
echo "check-cpu-baseline: PASS ($release)"
