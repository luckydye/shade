<p align="center">
  <img src="docs/assets/icon.png" width="112" alt="Shade">
</p>

<h1 align="center">Shade</h1>

<p align="center">
  Open-source, non-destructive GPU photo editing engine in Rust (<code>wgpu</code> / WebGPU) —<br>
  plus a reference desktop photo editor and media library.
</p>

<p align="center">
  <a href="https://github.com/luckydye/shade/releases/latest"><img src="https://img.shields.io/badge/release-latest-2563eb?style=flat-square&amp;labelColor=1b1b1b" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-1b1b1b?style=flat-square" alt="Apache-2.0 License"></a>
  <img src="https://img.shields.io/badge/Rust-1b1b1b?style=flat-square" alt="Rust">
  <img src="https://img.shields.io/badge/wgpu%20%2F%20WebGPU-1b1b1b?style=flat-square" alt="wgpu / WebGPU">
  <img src="https://img.shields.io/badge/ACEScct%20f32-1b1b1b?style=flat-square" alt="ACEScct f32">
</p>

<p align="center">
  <a href="shade-lib/README.md"><b>Embed libshade</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/luckydye/shade/releases/latest"><b>Download the desktop app</b></a>
  &nbsp;·&nbsp;
  <a href="docs/index.md"><b>Docs</b></a>
  &nbsp;·&nbsp;
  <a href="llms.txt"><b>llms.txt</b></a>
</p>

<p align="center">
  <img src="docs/assets/editor.png" width="100%" alt="Shade editing a rose photo with an adjustment layer">
</p>

Build any kind of photo editor — desktop, web, mobile, CLI, or AI-driven — on one color-managed, non-destructive GPU pipeline. The same Rust core (`libshade`) powers Shade's native macOS/Windows app, WebGPU browser editor, mobile prototypes, and CLI.

## Why Shade?

- **Embeddable non-destructive core (`libshade`)**: A typed `Document` edited via `Edit` commands addressed by stable `LayerId`s, with built-in undo/redo and versioned JSON persistence (`EditData`, `Preset`).
- **ACEScct `f32` GPU pipeline**: Rendered on Metal, Vulkan, DX12, and WebGPU via `wgpu`. Unedited sRGB renders bit-exact; wide-gamut and HDR images stay in `f32` working textures.
- **10 GPU adjustments**: Tone (exposure, contrast, blacks, whites, highlights, shadows, gamma), RGB curves, luminosity–saturation curves, color (saturation, vibrancy, temperature, tint, lift/gamma/gain color wheels), HSL, vignette, sharpen, bilateral & non-local means denoise, film grain, and highlight glow.
- **Layers, masks, and text**: Image, adjustment, text, and group layers with blend modes, opacity, crop/expand `Frame`, linear/radial gradient masks, brush masks, and raster subject masks.
- **Bring your own GPU device or run headless**: Use `Renderer::new()` standalone, share an existing `wgpu` device with `Renderer::with_device` + `render_to_texture`, or compile with `default-features = false` for CPU-only document editing and serialization.

## Quick start (Rust)

Add `libshade` to your `Cargo.toml`:

```toml
[dependencies]
libshade = "0.1"
```

```rust
use libshade::document::{Document, Edit};
use libshade::{
    AdjustmentOp, ColorParams, FloatImage, RenderRequest, Renderer, ToneParams,
};
use std::collections::HashMap;

async fn edit_image(rgba8: &[u8], width: u32, height: u32) -> Result<Vec<u8>, libshade::Error> {
    let image = FloatImage::from_srgb8_rgba(width, height, rgba8)?;
    let sources = HashMap::from([(1, image)]);

    let mut doc = Document::with_base_image(1, width, height);
    doc.apply(Edit::AddAdjustmentLayer {
        ops: vec![
            AdjustmentOp::Tone(ToneParams {
                exposure: 0.4,
                contrast: 0.15,
                ..ToneParams::NEUTRAL
            }),
            AdjustmentOp::Color(ColorParams {
                saturation: 1.2,
                ..ColorParams::NEUTRAL
            }),
        ],
    })?;

    let renderer = Renderer::new().await?;
    let rendered = renderer
        .render(doc.stack(), &sources, &RenderRequest::full(width, height))
        .await?;
    Ok(rendered.pixels)
}
```

Run the full embedding example (decode, edit, mask, undo, render, save/reload `EditData`):

```sh
cargo run -p libshade --example embed -- input.jpg output.png
```

## Architecture & Crates

| Crate / Package | Role |
| --- | --- |
| [`libshade`](shade-lib/) | **Embeddable core engine** (crates.io: `libshade`): `Document`, `Edit`, `LayerStack`, `Renderer` (`wgpu`), ACEScct color math, curves, crop, text layout. |
| [`libshade-decode`](shade-decode/) | Lightweight image decoder/encoder (Camera RAW, OpenEXR, JPEG, PNG, TIFF, WebP -> ACEScct `FloatImage`) with zero DB/network/GPU deps. |
| [`shade-wasm`](shade-wasm/) | Typed WebGPU / WebAssembly SDK (`ShadeDocument`, `ShadeRenderer`) for browser & TypeScript hosts (npm: `libshade`). |
| [`shade-io`](shade-io/) | Image decoding (JPEG, PNG, TIFF, WebP, EXR, RAW), thumbnails, S3 / CCAPI sources, library DB, peer sync. |
| [`shade-app`](shade-app/) | Application core (`EditorState`, library management, preview workers) used by Shade's hosts. |
| [`shade-gpui`](shade-gpui/) | Shared GPUI state, viewport canvas, overlays, and theme for native apps. |
| [`shade-desktop`](shade-desktop/) | Reference desktop photo editor & media library (macOS, Windows). |
| [`shade-web`](shade-web/) | Web front end (SolidJS + TypeScript on `shade-wasm`). |
| [`shade-mobile`](shade-mobile/) | Touch front end (iOS, Android — in progress). |
| [`shade-cli`](shade-cli/) | Command-line image & video batch editing tools. |
| `shade-segmentation`, `shade-tagging` | Optional ONNX models: SAM2.1 click-to-select subject masks & SigLIP2 auto-tagging. |

## Reference Desktop App

Shade also ships a full non-destructive photo editor and media library for macOS and Windows. It opens local folders, S3 buckets, or Canon cameras over CCAPI, edits images without touching originals, and syncs edits peer-to-peer.

### Download

- **macOS (Apple silicon, macOS 11+)**: Download `Shade-*-aarch64-apple-darwin.dmg` from the [latest release](https://github.com/luckydye/shade/releases/latest) and drag to Applications. *(Ad-hoc signed: right-click -> Open on first launch.)*
- **Windows (`x86_64`)**: Download `Shade-*-x86_64-pc-windows-msvc.zip` from the [latest release](https://github.com/luckydye/shade/releases/latest), extract, and run `Shade.exe`.

### Build from source

```sh
git clone https://github.com/luckydye/shade
cd shade
cargo run -p shade-desktop
```

On macOS, install the Metal shader toolchain first:

```sh
xcodebuild -downloadComponent MetalToolchain
```

With `make`:

```sh
make dev          # run the desktop app
make build        # macOS bundle at target/release/bundle/Shade.app
make web-wasm     # build the WebAssembly bundle (needs wasm-pack)
make web-dev      # run the web UI (needs Bun)
make lib-api      # check libshade's public API surface
make lib-package  # verify libshade crates.io package
make npm-build    # build publishable npm package (libshade)
```

### Shortcuts

| Action | Shortcut |
| --- | --- |
| Open / Export | `⌘O` / `⌘E` |
| Library / Editor | `⌘1` / `⌘2` |
| Undo / Redo | `⌘Z` / `⌘⇧Z` |
| Copy / Paste edits | `⌘C` / `⌘V` |
| Previous / Next image | `←` / `→` |
| Fit / Zoom | `⌘0` / `⌘+` / `⌘-` |
| View without adjustments | `\` |
| Delete layer | `Delete` |

On Windows, use `Ctrl` in place of `⌘`.

## Docs & AI Resources

- [Library embedding guide (`libshade`)](shade-lib/README.md)
- [WebGPU / TypeScript guide (`libshade` on npm)](shade-wasm/README.md)
- [Minimal WebGPU browser editor example](examples/web-editor/)
- [Agent Skill (`skills/libshade/SKILL.md`)](skills/libshade/SKILL.md)
- [LLM / Agent reference (`llms.txt`)](llms.txt)
- [Architecture and optional ONNX models](docs/index.md)
- [UI system](docs/ui-system.md)
- [File fingerprints and peer sync](docs/distributed-file-identification.md)

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
