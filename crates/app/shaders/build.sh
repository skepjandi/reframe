#!/usr/bin/env bash
# Compiles the shaders for every graphics system Qt draws with. Needs `qsb` (Qt Shader Tools). The results are
# committed, so that nobody else needs it.
set -euo pipefail
cd "$(dirname "$0")"
for shader in *.frag; do
  "${QSB:-qsb}" --glsl "300 es,150" --hlsl 50 --msl 12 -o "$shader.qsb" "$shader"
done
