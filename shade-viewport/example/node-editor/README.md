# @shade/viewport — node editor example

A minimal node-editor workspace using real HTML nodes in world space.

It demonstrates:

- **`createViewportControls`** for wheel pan/zoom and touch viewport gestures.
- **`createWorldOverlayLayer`** for HTML and SVG content that moves and scales
  with the viewport transform.
- **`drawWorldGrid`** for a camera-aware canvas grid. The same primitive can be
  configured as a pixel grid by using a 1-unit grid level.
- **`buildTransform`** / **`screenToWorld`** for placing and dragging graph
  content in world coordinates.

Graph behavior is intentionally local to the example. Node state, port hit
testing, connection state, and SVG connector paths are not library primitives.

## Run

```bash
cd example/node-editor
bun install
bun run dev
```

Then open the printed URL. Add nodes, drag them, and connect output ports to
input ports. Use two-finger pan and pinch or browser pinch to navigate.
