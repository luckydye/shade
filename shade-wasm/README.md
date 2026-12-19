# libshade (WebGPU / WASM)

**WebGPU / WebAssembly photo editing engine for the browser** — non-destructive, color-managed (`ACEScct` `f32`), powered by [Shade](https://github.com/luckydye/shade) in Rust.

## Features

- Multi-instance, strongly-typed `ShadeDocument` & `ShadeRenderer` API with full TypeScript `.d.ts` definitions.
- Non-destructive layer stack (image, adjustment, text, and group layers) with stable `LayerId`s and undo/redo.
- 10 GPU-accelerated adjustments rendered via WebGPU: tone, RGB curves, luminosity–saturation curves, color (with lift/gamma/gain wheels), HSL, vignette, sharpen, bilateral & NLM denoise, film grain, and glow.
- Masks (linear/radial gradients, brush strokes, raster masks), crop/expand frame, and versioned JSON edits & presets.
- Built-in decoding for JPEG, PNG, TIFF, WebP, EXR, and camera RAW files — or pass raw Canvas `ImageData` RGBA8 bytes directly.

## Requirements

- A browser with **WebGPU** support (`navigator.gpu`).
- Bundler (Vite, Webpack, esbuild) or native ESM environment that can load `.wasm` modules.
  - **Vite**: add `optimizeDeps: { exclude: ["libshade"] }` in `vite.config.ts` so Vite doesn't pre-bundle the `.wasm` URL.

## Quick start

```ts
import init, {
  ShadeDocument,
  ShadeRenderer,
  neutralTone,
  neutralColor,
} from "libshade";

await init();
const renderer = await ShadeRenderer.create();

// Load an encoded image (JPEG, PNG, TIFF, WebP, EXR, RAW)
// or use ShadeDocument.fromRgba8(width, height, imageData.data)
const doc = ShadeDocument.fromImageBytes(new Uint8Array(arrayBuffer), "photo.jpg");

const layerId = doc.apply({
  AddAdjustmentLayer: {
    ops: [
      { Tone: { ...neutralTone(), exposure: 0.4, contrast: 0.15 } },
      { Color: { ...neutralColor(), saturation: 1.2 } },
    ],
  },
});
doc.record();

// Render to sRGB RGBA8 pixels and draw onto a <canvas>
const frame = await renderer.render(doc);
const ctx = canvas.getContext("2d")!;
canvas.width = frame.width;
canvas.height = frame.height;
ctx.putImageData(
  new ImageData(new Uint8ClampedArray(frame.pixels), frame.width, frame.height),
  0,
  0,
);

// Non-destructive undo / redo and JSON persistence
doc.undo();
const editsJson = doc.exportEditsJson();
const presetJson = doc.exportPresetJson();
```

## Building from source

```sh
make npm-build
```

## License

Licensed under the [Apache License, Version 2.0](https://github.com/luckydye/shade/blob/main/LICENSE).
