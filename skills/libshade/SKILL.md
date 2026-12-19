---
name: libshade
description: Build non-destructive, GPU-accelerated photo editors, color grading tools, and batch image processors in Rust (wgpu) or TypeScript/WebGPU (WASM) using libshade. Use whenever a user asks to build a photo editor, image studio, color grading UI, LUT/preset engine, or non-destructive image pipeline.
---

# Building Photo Editors with `libshade`

`libshade` is an Apache-2.0, non-destructive GPU photo editing engine in Rust (`wgpu` / WebGPU) with an ACEScct `f32` working pipeline, layers, masks, text, undo/redo, and 10 GPU adjustments.

- **Rust**: `cargo add libshade` (+ `cargo add libshade-decode` for JPEG/PNG/TIFF/WebP/EXR decoding & encoding)
- **TypeScript / WebGPU**: `npm install libshade`

## Critical Rules (Avoid Common Bugs)

1. **Working color space is ACEScct `f32`**:
   - Never pass raw sRGB floats into `FloatImage`.
   - From 8-bit sRGB bytes: `FloatImage::from_srgb8_rgba(w, h, bytes)` or `FloatImage::from_srgb8_bgra(w, h, bytes)`.
   - From `f32` pixels in another space: `libshade::to_acescct_f32(&mut pixels, &ColorSpace::Srgb)`.
   - From encoded files (JPEG/PNG/TIFF/WebP/EXR): use `libshade_decode::decode_file(path)` / `decode_bytes(bytes, hint)`.
2. **Use `NEUTRAL` constants, never zeroed structs**:
   - `ToneParams::NEUTRAL` has `gamma: 1.0`.
   - `ColorParams::NEUTRAL` and `ColorWheel::NEUTRAL` have `saturation: 1.0` (`0.0` produces greyscale!).
   - In TypeScript, spread `neutralTone()`, `neutralColor()`, and `neutralColorWheel()`.
3. **Mutate only through `Document::apply(Edit::...)`**:
   - Layers are addressed by stable `LayerId`s returned by `doc.apply(...)`.
   - Call `doc.record(ts_ms)` (or `doc.record()` in JS) to close an undo step; call `doc.undo()` / `doc.redo()` to navigate history.
4. **No-GPU / headless mode (Rust)**:
   - Use `libshade = { version = "0.1", default-features = false }` when only manipulating `Document`, `EditData`, `Preset`, curves, crop, or text layout without `wgpu`.

## Rust Quick Start

```rust
use libshade::document::{Document, Edit};
use libshade::{AdjustmentOp, ColorParams, FloatImage, RenderRequest, Renderer, ToneParams};
use std::collections::HashMap;

async fn edit(rgba8: &[u8], w: u32, h: u32) -> Result<Vec<u8>, libshade::Error> {
    let sources = HashMap::from([(1, FloatImage::from_srgb8_rgba(w, h, rgba8)?)]);
    let mut doc = Document::with_base_image(1, w, h);

    let layer = doc.apply(Edit::AddAdjustmentLayer {
        ops: vec![
            AdjustmentOp::Tone(ToneParams { exposure: 0.4, contrast: 0.15, ..ToneParams::NEUTRAL }),
            AdjustmentOp::Color(ColorParams { saturation: 1.2, ..ColorParams::NEUTRAL }),
        ],
    })?.unwrap();
    doc.record(0.0);

    let renderer = Renderer::new().await?;
    let out = renderer.render(doc.stack(), &sources, &RenderRequest::full(w, h)).await?;
    Ok(out.pixels)
}
```

For existing `wgpu` GUI apps (`winit`, `egui`, `iced`, `bevy`, `gpui`), attach to the host device instead of CPU readback:

```rust
let renderer = Renderer::with_device(&adapter, device, queue);
let texture = renderer.render_to_texture(doc.stack(), &sources, &RenderRequest::full(w, h))?;
```

## TypeScript / WebGPU Quick Start

If using **Vite**, add `optimizeDeps: { exclude: ["libshade"] }` to `vite.config.ts` so Vite doesn't pre-bundle the `.wasm` URL.

```ts
import init, { ShadeDocument, ShadeRenderer, neutralTone, neutralColor } from "libshade";

await init();
const renderer = await ShadeRenderer.create();
const doc = ShadeDocument.fromImageBytes(new Uint8Array(arrayBuffer), "photo.jpg");

const layer = doc.apply({
  AddAdjustmentLayer: {
    ops: [
      { Tone: { ...neutralTone(), exposure: 0.4, contrast: 0.15 } },
      { Color: { ...neutralColor(), saturation: 1.2 } },
    ],
  },
});
doc.record();

const frame = await renderer.render(doc);
ctx.putImageData(
  new ImageData(new Uint8ClampedArray(frame.pixels), frame.width, frame.height),
  0,
  0,
);
```

## Parameter Ranges

- `ToneParams`: `exposure` `-5..=5` EV, `contrast` `-1..=1`, `blacks`/`whites` `-0.1..=0.1`, `highlights`/`shadows` `-1..=1` EV, `gamma` `0..=2` (neutral `1.0`).
- `ColorParams`: `saturation` `0..=2` (neutral `1.0`), `vibrancy`/`temperature`/`tint` `-1..=1`, `lift`/`gamma`/`gain` wheels `{ x: -1..=1, y: -1..=1, exposure: -2..=2, saturation: 0..=2 }`.
- `HslParams`: `red_*`/`green_*`/`blue_*` hue/sat/lum all `-1..=1`.
- `VignetteParams`: `amount` `0..=1`, `midpoint` `0..=1` (0.5), `feather` `0..=1` (0.2), `roundness` `0..=1` (1.0).
- `SharpenParams`: `amount` `0..=1`, `threshold` `0..=1`.
- `GrainParams`: `amount` `0..=1`, `size` `1..=8` px, `roughness` `0..=1` (0.5), `seed` `f32`.
- `GlowParams`: `amount` `0..=1`.
- `DenoiseParams`: `luma_strength` `0..=1`, `chroma_strength` `0..=1`, `mode` `0` (Bilateral) or `1` (NonLocalMeans).
