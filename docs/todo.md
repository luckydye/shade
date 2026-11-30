# shade-lib as an embeddable library: todo

## Intent

`shade-lib` should become an image editing library other applications can
embed (first candidate: `~/source/rewind`, a GPUI app that receives BGRA
frames). Embedders need a small, concrete, documented interface:

- **Document**: `shade_lib::document::Document` holds the layers; it changes
  only through `Edit`s addressed by stable `LayerId`s, has undo, and saves as
  `EditData` / `Preset`.
- **Renderer**: `Renderer::render` renders a `LayerStack` (read-only to hosts)
  as a `RenderRequest` asks, on its own wgpu device or the host's
  (`with_device`, `render_to_texture`). Everything else (GPU pipelines,
  uniforms, caches) stays crate-private.

The Shade apps are consumers like any embedder. `shade-app`'s `EditorState`
adapts the `Document` to the hosts' index-based protocols (web worker, GPUI)
until those move to `LayerId`s.

Ground rules: work in small committed steps; keep behaviour unchanged unless
an item says otherwise; mark backward-compatibility paths for old saved
documents `@deprecated`; integration tests over unit tests; run builds and
tests only when the user asks.

Only track embedding work here; unrelated bugs found along the way go elsewhere.

## Done

- [x] Typed errors in shade-app: `shade_app::Error` keeps `DocumentError`, `shade_lib::Error`, I/O, JSON, database, shade-io, image and task errors typed; `Invalid` holds messages about bad requests, `Internal` failures of the app's own machinery, and `Superseded` replaces the sentinel string the GPUI app compared against. The GPUI hosts use `shade_app::Result` and make text only where they show errors (`e81c9bc`)
- [x] Hosts address layers by `LayerId`: `EditorState` takes ids (`layer`, `group`, `from` / `to`) and returns the ids of new layers; the index adapter is gone. GPUI resolves ids from the current stack at click time; the web UI selects by id (`selectedLayerId`) and sends ids, with `LayerId` a branded TypeScript type so an index cannot pass as an id. The remote-control tool API keeps its documented indices and converts at its boundary. Browser preset restore no longer sends index -1 (`8219fd1`)
- [x] Typed host protocol: `LayerEntryInfo.kind` is `LayerKind`, `blend_mode` `BlendMode`, `EditParams.op` `AdjustmentKind`, plus `NewLayerKind`, `MaskKind`, `GradientKind`; same JSON, matching TypeScript unions (`21a43ec`)
- [x] Not done, by decision: a reusable render worker. Only shade-app has workers (previews and thumbnails), and its preview worker's queue coalesces jobs per artboard, which a generic queue would not; shade-wasm runs in a browser web worker without threads, and shade-cli renders sequentially without a worker. The shared part would be a few lines of thread setup, so embedders write their own loop around `Renderer`
- [x] `gpu` feature (default): the `Renderer`, wgpu, bytemuck and futures-channel. Without it shade-lib is the document, saved formats and text layout (`cargo check -p shade-lib --no-default-features`); shade-io and the GPUI crates use it that way, so image decoding builds without wgpu. `image` is narrowed to PNG (mask PNGs); `cosmic-text` stays, since text layers are part of documents, but drops the unused `swash`. `FloatImage::from_srgb8_rgba` / `from_srgb8_bgra` take 8-bit input (`814fec9`)
- [x] Versioned saves: `EditData` carries `version` 1, `Preset` moves to 2. Saves without a version (including bare layer arrays) and version 1 presets are migrated on the JSON in `document/migrate.rs` before strict parsing; the `serde(default)` shims for old saves are gone. `EditData::parse` / `Preset::parse` read saved edits. Fixtures of each older shape, plus the two presets bundled with the web build, load in `tests/saved_formats.rs` (`d1a48fb`)
- [x] f32 working textures: unedited sRGB renders bit-exact (was up to 3 codes off), the HDR fixture within one code (was 8); text layer and host output textures stay `Rgba16Float`. About twice the GPU time: a 2560x1600 preview takes 4.6 ms instead of 2.3 ms. Uploads and readbacks go in 64 MiB row bands, so exports of any size fit wgpu's buffer limits, and the renderer's own device requests the adapter's limits instead of the 8192 px default (`b66243a`)
- [x] GPUI selects layers by `LayerId`: the selection and the edited text layer are ids, resolved against the current stack, so they survive moves and deletes; adding, grouping and the text tool select the new layer by the id the editor returns (`f531bf2`)
- [x] Upgrade shade-lib to wgpu 30, the version gpui uses: one wgpu in the build. On Android, gpui_wgpu's `WgpuContext` (adapter, `Arc<Device>`, `Arc<Queue>`) fits `Renderer::with_device` directly; on macOS gpui renders through Metal, so there is no device to share. `Error::NoAdapter(cause)` and `Error::Poll` are new (`c4b277c`)
- [x] Verified `b2e3335`..`e1b3569`: the Shade crates build with all targets after two fixes (`ee92585`), shade-wasm checks for wasm32, and the tests of shade-lib (GPU tests included, snapshots unchanged), shade-io, shade-app, shade-cli and shade-gpui pass. `shade-lib/public-api.txt` is generated and `task lib:api` passes (`f939899`)
- [x] Public API check: `scripts/check-public-api.sh` (`task lib:api`) diffs public items, fields, variants and inherent methods with signatures, from rustdoc JSON, against `shade-lib/public-api.txt`. A script rather than `cargo test`, because cargo inside a cargo test contends for the build lock (`e1b3569`)
- [x] Private `LayerStack` fields and mutators: hosts read through `layers()`, `masks()`, `mask_params()`, `fonts()`, `frame()`, `background_color()`, `generation()`, and change stacks only through `Document`; `without_frame()` / `with_adjustments_hidden()` cover render-time variations. CLI, shade-app, tests and benches build stacks with `Edit`s (`87c8284`)
- [x] One sRGB 8-bit encoder: `OutputFormat::Rgba8Srgb` uses the GPU display encoder in RGBA order; the CPU decoder is gone. The two agreed within one code, so `adjustments_snapshots` may need regenerating (`1ca4ad4`)
- [x] Remove `ColorSpace::Custom`: it never carried profile bytes and rendered as sRGB; unrecognised profiles are `Unknown`. ICC support would need a colour-management dependency. `ColorSpace` is `Copy` (`6f22405`)
- [x] `DenoiseMode` enum instead of `DenoiseParams.mode: u32`, saved and sent as the same number; an unknown mode is now an error instead of bilateral (`67cfa2f`)
- [x] Drop the unused `make_default` parameter of `LayerStack::register_system_font` (`76821f1`)
- [x] Not done, by decision: font ids capped below 2^53. The web worker `JSON.parse`s snapshots, presets and pasted edits that carry `style.font_id`, so the cap protects saved data the web reads, not just the wasm boundary; a host-side mapping would not cover it
- [x] Embedding example `shade-lib/examples/embed.rs`: decode, edit a `Document` by `LayerId` with undo, render, save the edits and check they reload to the same pixels (`15fc744`)
- [x] `Renderer::with_device(adapter, device, queue)` and `render_to_texture` for hosts that run wgpu themselves: the texture is the linear premultiplied `Rgba16Float` that `render` reads back for `OutputFormat::RgbaF16Linear` (premultiplied on the GPU now); `shade_lib::wgpu` re-export; `tests/host_device.rs` (`a358aca`)
- [x] One render API: `Renderer::render(stack, sources, &RenderRequest)` (region, size, quality, dirty rect, `OutputFormat`) replaces the six `render_*` methods; sources are always passed as a map and the renderer keeps their uploads by texture id and pixel buffer. Behaviour changes: a missing source is an error for every format (exports used to skip the layer); CLI video frames encode sRGB exactly instead of through a LUT that skipped the gamut matrix; the thumbnail worker and wasm image load call `trim_memory()` (also frees pooled work textures) instead of `clear_image_cache()` (`b2e3335`, `c58ab9f`)
- [x] Clean up public types: curves as control points, plain params without GPU padding, typed `Error`, one `PreviewQuality` / `PixelRect` (`ce65e05`, `9bfb99b`)
- [x] Narrow the public API to the document and the renderer; remove unused code (`6ee642b`)
- [x] `shade_lib::document`: `Document`, `Edit`, `LayerId`, undo, `EditData`, `Preset` (`d7eb879`)
- [x] Fix `shade-gpui/tests/canvas_parity.rs` `viewport_camera_math`: it compared JSON key order, which gpui's serde_json `preserve_order` changes; keys now compare as sets
- [x] Fix `shade-lib/tests/adjustments_snapshots.rs`: snapshots dated from May and the test stopped at the first mismatch, hiding drift from later shader work (tone split, white balance, vibrancy, colour wheels). It now reports every mismatch; the colour case uses `saturation: 1.2` (saturation became a multiplier); 19 snapshots regenerated; sRGB noop tolerance 3 (f16 rounding, see below)
- [x] Fix the shade-cli and shade-io tests: fixtures moved to `shade-lib/tests/fixtures`; `shade-cli edit` converted images to ACEScct twice, `stack` not at all, and `video` fed linear sRGB in and gamma-encoded sRGB out; negative CLI values (`--exposure -2`) were rejected; grain was zero at size 1 at full resolution (sampled on the noise lattice); the camera-only `ccapi::my_test` is ignored
