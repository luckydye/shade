# libshade (WebGPU / WASM)

**WebGPU / WebAssembly bindings for [Shade](https://github.com/luckydye/shade)** — a non-destructive, color-managed (`ACEScct` `f32`) GPU photo editing engine written in Rust.

## Features

- Non-destructive layer stack (image, adjustment, text, and group layers) with stable `LayerId`s and undo/redo.
- 10 GPU-accelerated adjustments rendered via WebGPU: tone, RGB curves, luminosity–saturation curves, color (with lift/gamma/gain wheels), HSL, vignette, sharpen, bilateral & NLM denoise, film grain, and glow.
- Masks (linear/radial gradients, brush strokes, raster masks), crop/expand frame, and versioned JSON presets & snapshots.
- Built-in decoding for JPEG, PNG, TIFF, WebP, EXR, and camera RAW files.

## Requirements

- A browser with **WebGPU** support (`navigator.gpu`).
- Bundler or native ESM environment that can load `.wasm` modules.

## Usage

```ts
import init, * as shade from "libshade";

await init();
await shade.init_renderer();

// Load an image buffer (JPEG, PNG, TIFF, WebP, EXR, or RAW)
const meta = shade.load_image_bytes(new Uint8Array(arrayBuffer));

// Apply non-destructive mutations and render
shade.apply_mutation({ type: "add_layer", kind: "adjustment" });
```

## Building the npm package from source

```sh
make npm-build
# Or with an npm scope:
make npm-build NPM_SCOPE=libshade
```

## License

Licensed under the [Apache License, Version 2.0](https://github.com/luckydye/shade/blob/main/LICENSE).
