# @shade/viewport — basic example

A minimal infinite-canvas viewport built on `@shade/viewport`, using Vite.

It renders one artboard with a procedurally generated image tile and wires up
the library primitives:

- **`buildTransform`** — turns camera + screen + fit reference into a
  world→screen transform every frame.
- **`compositeArtboard`** — draws the tile onto the 2D canvas at the right
  screen position and scale.
- **`clampCamera`** — keeps panning inside the artboard bounds.
- **`screenToWorld`** — anchors wheel-zoom on the point under the cursor.
- **`computeFitScale`** — drives the "Fit" and "1:1" buttons.
- **`makeBrushCursor`** — a zoom-aware brush cursor you can toggle on.
- **`createAnchorLayer`** — attaches an HTML control (the font-size picker) to a
  text box living in artboard space. It stays a constant screen size and tracks
  the box as you pan, zoom, and resize the text.

## Run

```bash
cd example
bun install
bun run dev
```

Then open the printed URL. Drag to pan, scroll to zoom.

The Vite config aliases `@shade/viewport` to `../src`, so the example always
runs against the live library source — no build step required.
