#!/usr/bin/env bash
# Download the SAM2.1 hiera-tiny subject picker (Apache-2.0) used by the
# "Select subject" tool. `models/` is gitignored; this script is the only way
# the model enters a checkout.
set -euo pipefail
cd "$(dirname "$0")/.."

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$@"
    else
        shasum -a 256 "$@"
    fi
}

DEST="models/sam2.1-hiera-tiny"
BASE="https://huggingface.co/onnx-community/sam2.1-hiera-tiny-ONNX/resolve/main/onnx"

# filename:sha256
FILES=(
    "vision_encoder_int8.onnx:d848e08b747ba44ee59b31246988528d5ecc67d1e1c0a2f5c08395c86d92176f"
    "vision_encoder_int8.onnx_data:4359d45f8aafcbc69f945e714af7fb06b74b24c753b5af86b6a230ecd0e737bc"
    "prompt_encoder_mask_decoder_int8.onnx:e53727dc441a3c8716dd4a606d5bbf920e33e7545d1a6ff843c9fb804c7d19b6"
    "prompt_encoder_mask_decoder_int8.onnx_data:fdb3179a32388267a944a416c0f992c77a138b69a4bfd94f0bbf7089430d7489"
)

mkdir -p "$DEST"
for entry in "${FILES[@]}"; do
    file="${entry%%:*}"
    expected="${entry##*:}"
    path="$DEST/$file"
    if [[ -f "$path" ]] && echo "$expected  $path" | sha256 -c - >/dev/null 2>&1; then
        echo "already present: $path"
        continue
    fi
    echo "downloading $file"
    curl -L --fail --progress-bar -o "$path.part" "$BASE/$file"
    mv "$path.part" "$path"
done

for entry in "${FILES[@]}"; do
    file="${entry%%:*}"
    expected="${entry##*:}"
    echo "$expected  $DEST/$file" | sha256 -c -
done
echo "subject picker ready"
