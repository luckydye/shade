# shade-lib as an embeddable library: todo

## Intent

`shade-lib` should become an image editing library other applications can
embed (first candidate: `~/source/rewind`, a GPUI app that receives BGRA
frames). Embedders need a small, concrete, documented interface:

- **Document**: `shade_lib::document::Document` holds the layers; it changes
  only through `Edit`s addressed by stable `LayerId`s, has undo, and saves as
  `EditData` / `Preset`.
- **Renderer**: `Renderer` renders a `LayerStack` to pixels. Everything else
  (GPU pipelines, uniforms, caches) stays crate-private.

The Shade apps are consumers like any embedder. `shade-app`'s `EditorState`
adapts the `Document` to the hosts' index-based protocols (web worker, GPUI)
until those move to `LayerId`s.

Ground rules: work in small committed steps; keep behaviour unchanged unless
an item says otherwise; mark backward-compatibility paths for old saved
documents `@deprecated`; integration tests over unit tests; run builds and
tests only when the user asks.

Only track embedding work here; unrelated bugs found along the way go elsewhere.

- [ ] shade-lib is on wgpu 23, gpui on wgpu 30: upgrade so GPUI hosts can pass their device to `Renderer::with_device`
- [ ] GPUI layer selection and layer tools by `LayerId`

### API hardening
- [ ] One sRGB 8-bit encoder: `OutputFormat::Rgba8Srgb` encodes on the CPU, `Bgra8Display` on the GPU (they agree within 1 code)
- [ ] Private `LayerStack` fields: hosts read through accessors and change it only through `Document`
- [ ] `DenoiseMode` enum instead of `DenoiseParams.mode: u32`
- [ ] Support `ColorSpace::Custom` (ICC) or remove it
- [ ] Drop the unused `make_default` parameter of `LayerStack::register_system_font`
- [ ] Public API check in tests, so changes to the API are deliberate
- [ ] Font ids are capped below 2^53 so the web can hold them as JS numbers: a web concern inside the core; keep it a host-side mapping instead

### Precision
- [ ] f32 accumulator (or fewer f16 round trips) if 8-bit-exact output matters: an sRGB image rendered without edits is off by up to 3 codes in saturated highlights, because source, crop and composite each store it as f16

### Saved format
- [ ] Versioned `EditData` with explicit migrations instead of `serde(default)` shims
- [ ] Fixture files of old saves, loaded in tests

### Dependencies and portability
- [ ] `gpu` feature: `Document` without wgpu (server, CLI, wasm without GPU)
- [ ] Narrow or optional `image` (mask PNGs) and `cosmic-text` (text layout)
- [ ] Helpers to build a `FloatImage` from 8-bit sRGB / BGRA input

### Host integration
- [ ] Reusable render worker (`Renderer` is not `Sync`; shade-app, shade-wasm and shade-cli each have their own)

### App
- [ ] Web UI layer selection by `LayerId`; then remove the index adapter in `EditorState`
- [ ] Typed errors in shade-app instead of `Result<_, String>` (wrap `DocumentError` and `shade_lib::Error`)
- [ ] Typed host protocol: `LayerEntryInfo.kind` / `blend_mode` and `EditParams.op` are strings; use enums

## Done

- [x] Embedding example `shade-lib/examples/embed.rs`: decode, edit a `Document` by `LayerId` with undo, render, save the edits and check they reload to the same pixels (`15fc744`)
- [x] `Renderer::with_device(adapter, device, queue)` and `render_to_texture` for hosts that run wgpu themselves: the texture is the linear premultiplied `Rgba16Float` that `render` reads back for `OutputFormat::RgbaF16Linear` (premultiplied on the GPU now); `shade_lib::wgpu` re-export; `tests/host_device.rs` (`a358aca`)
- [x] One render API: `Renderer::render(stack, sources, &RenderRequest)` (region, size, quality, dirty rect, `OutputFormat`) replaces the six `render_*` methods; sources are always passed as a map and the renderer keeps their uploads by texture id and pixel buffer (`b2e3335`, `c58ab9f`)
- [x] Clean up public types: curves as control points, plain params without GPU padding, typed `Error`, one `PreviewQuality` / `PixelRect` (`ce65e05`, `9bfb99b`)
- [x] Narrow the public API to the document and the renderer; remove unused code (`6ee642b`)
- [x] `shade_lib::document`: `Document`, `Edit`, `LayerId`, undo, `EditData`, `Preset` (`d7eb879`)
- [x] Fix `shade-gpui/tests/canvas_parity.rs` `viewport_camera_math`: it compared JSON key order, which gpui's serde_json `preserve_order` changes; keys now compare as sets
- [x] Fix `shade-lib/tests/adjustments_snapshots.rs`: snapshots dated from May and the test stopped at the first mismatch, hiding drift from later shader work (tone split, white balance, vibrancy, colour wheels). It now reports every mismatch; the colour case uses `saturation: 1.2` (saturation became a multiplier); 19 snapshots regenerated; sRGB noop tolerance 3 (f16 rounding, see below)
- [x] Fix the shade-cli and shade-io tests: fixtures moved to `shade-lib/tests/fixtures`; `shade-cli edit` converted images to ACEScct twice, `stack` not at all, and `video` fed linear sRGB in and gamma-encoded sRGB out; negative CLI values (`--exposure -2`) were rejected; grain was zero at size 1 at full resolution (sampled on the noise lattice); the camera-only `ccapi::my_test` is ignored
