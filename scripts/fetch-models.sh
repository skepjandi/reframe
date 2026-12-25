#!/usr/bin/env bash
# Dev-time model fetcher. NOT part of the app: Reframe never touches the network. Downloads the
# pinned model files into vendor/models/ (git-ignored) so model-in-the-loop tests can run.
# Every file is verified against a SHA-256 pinned here (and in crates/neural/models.toml);
# a mismatch deletes the download and fails. Licences: docs/wiki/model-research.md.
#
# Usage: scripts/fetch-models.sh [dest-dir]      (default: vendor/models)
set -euo pipefail

dest="${1:-$(cd "$(dirname "$0")/.." && pwd)/vendor/models}"
mkdir -p "$dest"

# name|sha256|url
MODELS=(
  "ggml-tiny-q5_1.bin|818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7|https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin"
  "ggml-silero-v6.2.0.bin|2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987|https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin"
  "u2netp.onnx|309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8|https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx"
  "face_landmarker.task|64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff|https://huggingface.co/litert-community/MediaPipe-FaceLandmarker/resolve/main/face_landmarker.task"
  # Small ONNX test model (onnx/models, Apache-2.0) for the generic runtime smoke test.
  "mnist-8.onnx|2f06e72de813a8635c9bc0397ac447a601bdbfa7df4bebc278723b958831c9bf|https://github.com/onnx/models/raw/main/validated/vision/classification/mnist/model/mnist-8.onnx"
)

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

for entry in "${MODELS[@]}"; do
  IFS='|' read -r name sha url <<<"$entry"
  target="$dest/$name"
  if [[ -f "$target" && "$(sha256_of "$target")" == "$sha" ]]; then
    echo "ok       $name"
    continue
  fi
  echo "fetching $name"
  tmp="$target.part"
  curl --fail --location --silent --show-error --proto '=https' --tlsv1.2 -o "$tmp" "$url"
  actual="$(sha256_of "$tmp")"
  if [[ "$actual" != "$sha" ]]; then
    rm -f "$tmp"
    echo "SHA-256 mismatch for $name: expected $sha, got $actual" >&2
    exit 1
  fi
  mv "$tmp" "$target"
done
echo "models ready in $dest"
