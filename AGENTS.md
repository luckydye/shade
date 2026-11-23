# Shade

A photo editor and media library. One Rust image pipeline, several front ends.

## Which UI?

**The primary app is the native desktop app (`shade-desktop`, GPUI).** Unless a
request explicitly says "web", UI bugs, screenshots and feature requests are about
the native app. Several native modules are ports of web code (the comments say
"port of `Viewport.tsx`" and similar), so the same feature usually exists in both:
change the native one, and ask before touching the web twin as well.

| Front end | Crates | Run |
| --- | --- | --- |
| Desktop (primary) | `shade-desktop` (views) on `shade-gpui` (store, canvas, overlays, theme) | `task dev` |
| Touch (iOS, Android) | `shade-mobile` on `shade-gpui` | `task mobile:dev` |
| Web | `shade-web` (SolidJS + TS) on `shade-wasm` | `task web:dev` |

## Crates

- `shade-lib`: GPU image pipeline (wgpu): color, compositing, adjustments, preview rendering. `document` is the editable document: `Document`, applying `Edit`s by `LayerId`, undo, saved `EditData` and `Preset`s. Also owns the editor math shared by native and web (curves, crop, geometry).
- `shade-io`: image decoding (RAW via rawler, EXR, TIFF, ...), thumbnails, library sources, p2p sync.
- `shade-app`: application core. `editor` adapts the `Document` to the hosts' index-based protocols (`EditorState`); `App` (feature `native`) is the core the GPUI apps own.
- `shade-gpui`: GPUI state and logic shared by desktop and mobile, including the canvas math (`canvas_math`). No screen layouts here.
- `shade-desktop`: desktop views (`src/views/`: editor/viewport, inspector, layers, library, ...).
- `shade-mobile`: touch views.
- `shade-wasm`: web host of the editor core.
- `shade-cli`: command-line tools.
- `shade-tagging`, `shade-segmentation`: ONNX models (auto tagging, SAM subject picking).

## Where things live (native)

- Viewport painting: `shade-gpui/src/stage.rs`. Viewport input and gestures: `shade-gpui/src/canvas.rs`.
- Canvas geometry (transforms, crop, snapping, curves, scopes): `shade-gpui/src/canvas_math/`; shared editor math lives in `shade-lib`.
- Floating viewport chrome (artboard titlebar, tool bar, zoom pill): `shade-desktop/src/views/editor.rs`.
- Theme tokens: `shade-gpui/src/theme.rs`. More docs: `docs/`.
