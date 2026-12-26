#!/usr/bin/env bash
# Libraries with one instruction each, assembled for the computer that runs this.
set -euo pipefail
cd "$(dirname "$0")/../.."
command -v cc > /dev/null && command -v objdump > /dev/null || { echo "skipped: no compiler"; exit 0; }
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT

expect() { # status, name, function, instruction
  local want="$1" lib="$tmp/$2/build/whisper-rs-sys-1/out/lib" got=0
  mkdir -p "$lib"
  # The first label of a Mach-O section is hidden behind one of the assembler's own.
  printf '.text\nnop\n.globl %s\n%s:\n%s\n' "$3" "$3" "$4" > "$tmp/$2.s"
  cc -c "$tmp/$2.s" -o "$tmp/$2.o"
  ar rc "$lib/libggml-cpu.a" "$tmp/$2.o"
  scripts/check-cpu-baseline.sh "$tmp/$2" > "$tmp/out" 2>&1 || got=$?
  [ "$got" = "$want" ] || { echo "FAIL $2: exit $got, expected $want"; cat "$tmp/out"; exit 1; }
}
dot=ggml_vec_dot_f32
case "$(uname -m)" in
  x86_64)
    expect 0 avx2 $dot 'vfmadd231ps %ymm1, %ymm2, %ymm15'
    expect 1 avx512 $dot 'vmovups %zmm0, 0x100(%rbp)'
    expect 1 avx512vl $dot 'vmovdqu8 %ymm17, %ymm1'
    expect 1 vnni $dot 'vpdpbusd %ymm1, %ymm2, %ymm3'
    ;;
  arm64 | aarch64)
    expect 0 dotprod $dot '.arch armv8.4-a+dotprod
sdot v0.4s, v1.16b, v2.16b'
    expect 1 i8mm $dot '.arch armv8.6-a+i8mm
smmla v0.4s, v1.16b, v2.16b'
    ;;
  *) echo "skipped: $(uname -m)"; exit 0 ;;
esac
expect 1 other_code something_else nop
if scripts/check-cpu-baseline.sh "$tmp/missing" > /dev/null 2>&1; then echo "FAIL: nothing to check passes"; exit 1; fi
echo "PASS check-cpu-baseline"
