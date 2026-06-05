# @shade/viewport — basic example

A minimal infinite-canvas viewport built on `@shade/viewport`, using Vite.

It renders one artboard with a procedurally generated image tile and wires up
the library primitives:

- **`buildTransform`** — turns camera + screen + fit reference into a
  world→screen transform every frame.
- **`createViewportControls`** — wires wheel pan/zoom and two-touch viewport
  gestures to the example's camera state.
- **`compositeArtboard`** — draws the tile onto the 2D canvas at the right
  screen position and scale.
- **`screenToWorld`** — converts pointer samples into world coordinates for
  drawing and text-layer dragging.
- **`computeFitScale`** — drives the "Fit" and "1:1" buttons.
- **`computeSnapGuides`** / **`drawSnapGuides`** — collect visible artboard and
  layer edge/center guides around the current camera and draw them over the
  viewport.
- **`createFreehandStrokeBuilder`** / **`drawFreehandStroke`** — record
  viewport-level world-space freehand paths and render their smoothed Bezier
  curves outside any artboard clipping. The demo scales stroke width from
  pointer velocity.
- **`makeBrushCursor`** — a zoom-aware brush cursor used by the brush tool.
- **`createAnchorLayer`** — attaches an HTML control (the font-size picker) to a
  text box living in artboard space. It stays a constant screen size and tracks
  the box as you pan, zoom, and resize the text.

## Run

```bash
cd example/basic
bun install
bun run dev
```

Then open the printed URL. Use two-finger pan, pinch to zoom, drag the text
layer to test snapping, or toggle Brush to add freehand strokes in world space.

The Vite config aliases `@shade/viewport` to `../../src`, so the example always
runs against the live library source — no build step required.
