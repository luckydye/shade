# libshade

**Non-destructive GPU photo editing engine in Rust (`wgpu`).**

`libshade` is the core editing and rendering library behind [Shade](https://github.com/luckydye/shade). Embed it in desktop apps, web apps (via WebGPU/WASM), mobile apps, CLIs, or server pipelines to get a color-managed, non-destructive layer stack and GPU renderer.

## Features

- **Non-destructive `Document`**: Edit layers through typed `Edit` commands addressed by stable `LayerId`s, with built-in undo/redo and versioned JSON persistence (`EditData`, `Preset`).
- **ACEScct `f32` GPU pipeline**: Powered by `wgpu` (Metal, Vulkan, DX12, WebGPU). Unedited sRGB images render bit-exact; wide-gamut and HDR sources stay in `f32` working textures.
- **10 GPU adjustments**: Tone (exposure, contrast, blacks, whites, highlights, shadows, gamma), RGB curves, luminosity–saturation curves, color (saturation, vibrancy, temperature, tint, lift/gamma/gain wheels), HSL, vignette, sharpen, bilateral & NLM denoise, film grain, and highlight glow.
- **Layers, masks, and text**: Image, adjustment, text, and group layers with blend modes, opacity, output `Frame` (crop/expand), linear/radial gradient masks, brush masks, and raster subject masks.
- **Bring your own GPU device**: Use `Renderer::new()` for a standalone `wgpu` device, or `Renderer::with_device(...)` + `Renderer::render_to_texture(...)` to integrate directly into an existing `wgpu` renderer.
- **Headless / no-GPU mode**: Disable default features (`default-features = false`) to use `Document`, `Edit`, `EditData`, `Preset`, color math, and text layout without `wgpu`.

## Quick start

```rust
use libshade::document::{Document, Edit};
use libshade::{
    AdjustmentOp, ColorParams, FloatImage, RenderRequest, Renderer, ToneParams,
};
use std::collections::HashMap;

async fn edit_image(rgba8: &[u8], width: u32, height: u32) -> Result<Vec<u8>, libshade::Error> {
    // 1. Convert 8-bit sRGB pixels into the ACEScct working space.
    let image = FloatImage::from_srgb8_rgba(width, height, rgba8)?;
    let sources = HashMap::from([(1, image)]);

    // 2. Build a non-destructive document.
    let mut doc = Document::with_base_image(1, width, height);
    doc.apply(Edit::AddAdjustmentLayer {
        ops: vec![
            AdjustmentOp::Tone(ToneParams {
                exposure: 0.5,
                contrast: 0.15,
                ..ToneParams::NEUTRAL
            }),
            AdjustmentOp::Color(ColorParams {
                saturation: 1.15,
                ..ColorParams::NEUTRAL
            }),
        ],
    })?;

    // 3. Render on the GPU to sRGB RGBA8.
    let renderer = Renderer::new().await?;
    let output = renderer
        .render(doc.stack(), &sources, &RenderRequest::full(width, height))
        .await?;
    Ok(output.pixels)
}
```

See [`examples/embed.rs`](https://github.com/luckydye/shade/blob/main/shade-lib/examples/embed.rs) for a complete runnable example covering masks, undo, and saving/reloading `EditData`.

## License

Licensed under the [Apache License, Version 2.0](https://github.com/luckydye/shade/blob/main/LICENSE).
