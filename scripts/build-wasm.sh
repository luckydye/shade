#!/usr/bin/env bash
# Requires: wasm-pack (https://rustwasm.github.io/wasm-pack/installer/)
set -euo pipefail
cd "$(dirname "$0")/.."
wasm-pack build shade-wasm \
  --target web \
  --out-dir ../shade-web/src/wasm \
  --no-pack \
  --release
echo "WASM build complete -> shade-web/src/wasm/"
