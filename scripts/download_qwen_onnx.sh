#!/usr/bin/env bash
set -euo pipefail

MODEL_REPO="onnx-community/Qwen2.5-0.5B-Instruct"
BASE_URL="https://huggingface.co/${MODEL_REPO}/resolve/main"
DEST_DIR="${RS_TELEX_MODEL_DIR:-$HOME/.local/share/rs-telex/models/Qwen2.5-0.5B-Instruct}"
ONNX_VARIANT="${1:-model_int8.onnx}"

mkdir -p "${DEST_DIR}/onnx"

echo "=== Downloading ${MODEL_REPO} (${ONNX_VARIANT}) to ${DEST_DIR} ==="

for file in "config.json" "generation_config.json" "tokenizer.json" "tokenizer_config.json" "special_tokens_map.json"; do
    echo "-> Fetching ${file}..."
    curl -L --fail --progress-bar "${BASE_URL}/${file}" -o "${DEST_DIR}/${file}"
done

echo "-> Fetching onnx/${ONNX_VARIANT}..."
curl -L --fail --progress-bar "${BASE_URL}/onnx/${ONNX_VARIANT}" -o "${DEST_DIR}/onnx/${ONNX_VARIANT}"

echo "=== Successfully installed ${MODEL_REPO} in ${DEST_DIR} ==="
echo "Tip: Ensure python3-onnxruntime and python3-tokenizers (or pip install onnxruntime tokenizers numpy) are installed."
