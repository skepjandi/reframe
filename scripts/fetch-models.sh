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
  "vision_encoder_fp16.onnx|7773e79d589dada8e1e630cc7eb18b17b2c5b4faeb1eaab5ebf9df618ecbd50a|https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/b9034919d2d898944252ac8984061e0efa48ed21/onnx/vision_encoder_fp16.onnx"
  "vision_encoder_fp16.onnx_data|a4dd3759e9b6a476d991fb3493787992e78777e51462695e1bede71ae258103e|https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/b9034919d2d898944252ac8984061e0efa48ed21/onnx/vision_encoder_fp16.onnx_data"
  "prompt_encoder_mask_decoder_fp16.onnx|00ac7200451f246e8307aa1a1648113f47dc45625738406403a0e6b86c69fc55|https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/b9034919d2d898944252ac8984061e0efa48ed21/onnx/prompt_encoder_mask_decoder_fp16.onnx"
  "prompt_encoder_mask_decoder_fp16.onnx_data|027b457a53f5bd76bb401c59555448451d04b4eab6d2f6a6758406b40133ee2c|https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/b9034919d2d898944252ac8984061e0efa48ed21/onnx/prompt_encoder_mask_decoder_fp16.onnx_data"
  "ppocrv6-small-det.onnx|d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e|https://huggingface.co/PaddlePaddle/PP-OCRv6_small_det_onnx/resolve/28fe5895c24fd108c19eb3e8479f4ab385fbfc62/inference.onnx"
  "ppocrv6-small-rec.onnx|5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634|https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.onnx"
  "ppocrv6-small-rec.yml|ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1|https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/b8f84f0b80c529de40b4fbb3544b84fa7233a513/inference.yml"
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
