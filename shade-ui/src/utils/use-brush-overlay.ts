import { type Accessor, createEffect, createSignal } from "solid-js";
import { state } from "./editor-store";

// Lower bound for the overlay's long edge; the actual size tracks the
// viewport's device-pixel resolution (see `init`) and is capped at the mask's
// native canvas resolution.
const MIN_LONG_EDGE = 1024;
const OVERLAY_R = 220;
const OVERLAY_G = 30;
const OVERLAY_B = 30;
const OVERLAY_ALPHA = 0.4;

export function useBrushOverlay(active: Accessor<boolean>): {
  stamp: (
    imageX: number,
    imageY: number,
    radius: number,
    softness: number,
    erase: boolean,
  ) => void;
  canvas: Accessor<HTMLCanvasElement | null>;
} {
  const [canvas, setCanvas] = createSignal<HTMLCanvasElement | null>(null);
  let pixels: Uint8Array | null = null;

  const init = () => {
    const w = state.canvasWidth;
    const h = state.canvasHeight;
    if (w === 0 || h === 0) return;
    // Match the overlay to the viewport's device-pixel resolution so live
    // painting stays crisp on large canvases, but never exceed the mask's
    // native (canvas) resolution.
    const dpr = window.devicePixelRatio || 1;
    const maxLong = Math.max(
      MIN_LONG_EDGE,
      Math.round(Math.max(state.viewportScreenWidth, state.viewportScreenHeight) * dpr),
    );
    const scale = Math.min(1, maxLong / Math.max(w, h));
    const tw = Math.max(1, Math.round(w * scale));
    const th = Math.max(1, Math.round(h * scale));

    const next = document.createElement("canvas");
    next.width = tw;
    next.height = th;
    pixels = new Uint8Array(tw * th);
    setCanvas(next);
  };

  createEffect(() => {
    if (!active()) {
      pixels = null;
      setCanvas(null);
      return;
    }
    init();
  });

  const stamp = (
    imageX: number,
    imageY: number,
    radius: number,
    softness: number,
    erase: boolean,
  ) => {
    const c = canvas();
    if (!c || !pixels) return;
    const ctx = c.getContext("2d");
    if (!ctx) return;
    const tw = c.width;
    const th = c.height;
    const scaleX = tw / state.canvasWidth;
    const cx = Math.round(imageX * scaleX);
    const cy = Math.round(imageY * (th / state.canvasHeight));
    const tr = radius * scaleX;
    const rCeil = Math.ceil(tr);
    const hardEdge = 1 - softness;
    // Only the brush footprint is touched and repainted, so overlay cost scales
    // with brush area rather than the (now much larger) full canvas.
    const x0 = Math.max(0, cx - rCeil);
    const y0 = Math.max(0, cy - rCeil);
    const x1 = Math.min(tw - 1, cx + rCeil);
    const y1 = Math.min(th - 1, cy + rCeil);
    if (x1 < x0 || y1 < y0) return;
    for (let py = y0; py <= y1; py++) {
      for (let px = x0; px <= x1; px++) {
        const dx = px - cx;
        const dy = py - cy;
        const dist = Math.sqrt(dx * dx + dy * dy);
        const t = Math.min(1, dist / (tr + 0.001));
        const alpha =
          t <= hardEdge
            ? 1
            : 0.5 * (1 + Math.cos((Math.PI * (t - hardEdge)) / (1 - hardEdge + 0.001)));
        const idx = py * tw + px;
        if (erase) {
          const floor = Math.round((1 - alpha) * 255);
          pixels[idx] = Math.min(pixels[idx], floor);
        } else {
          pixels[idx] = Math.max(pixels[idx], Math.round(alpha * 255));
        }
      }
    }
    // Repaint just the dirty rect from the accumulated coverage.
    const bw = x1 - x0 + 1;
    const bh = y1 - y0 + 1;
    const imgData = ctx.createImageData(bw, bh);
    for (let yy = 0; yy < bh; yy++) {
      const srcRow = (y0 + yy) * tw + x0;
      const dstRow = yy * bw;
      for (let xx = 0; xx < bw; xx++) {
        const d = (dstRow + xx) * 4;
        imgData.data[d + 0] = OVERLAY_R;
        imgData.data[d + 1] = OVERLAY_G;
        imgData.data[d + 2] = OVERLAY_B;
        imgData.data[d + 3] = Math.round(pixels[srcRow + xx] * OVERLAY_ALPHA);
      }
    }
    ctx.putImageData(imgData, x0, y0);
  };

  return { stamp, canvas };
}
