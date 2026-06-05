import {
  type Artboard,
  buildTransform,
  compositeArtboard,
  computeFitScale,
  computeSnapGuides,
  createFreehandStrokeBuilder,
  createAnchorLayer,
  drawSnapGuides,
  drawFreehandStroke,
  type FitReference,
  type FreehandStroke,
  type FreehandStrokeBuilder,
  makeBrushCursor,
  type RenderedTile,
  type ScreenSize,
  type SnapGuide,
  screenToWorld,
  type ViewportCamera,
  type WorldTransform,
  worldToScreen,
} from "@shade/viewport";
import * as Y from "yjs";

// ---------------------------------------------------------------------------
// Scene: a single artboard at the world origin with one full-cover image tile.
// ---------------------------------------------------------------------------

const ART_W = 1200;
const ART_H = 800;

const initialArtboard: Artboard = { worldX: 0, worldY: 0, width: ART_W, height: ART_H };
let artboard: Artboard = { ...initialArtboard };

function fitReference(): FitReference {
  return {
    x: artboard.worldX,
    y: artboard.worldY,
    width: artboard.width,
    height: artboard.height,
  };
}

// Procedurally paint an ImageData so the example needs no asset files. The
// compositor caches a canvas surface per ImageData identity, so we build it once.
function makeTile(): RenderedTile {
  const canvas = document.createElement("canvas");
  canvas.width = ART_W;
  canvas.height = ART_H;
  const ctx = canvas.getContext("2d")!;

  const grad = ctx.createLinearGradient(0, 0, ART_W, ART_H);
  grad.addColorStop(0, "#2b3a67");
  grad.addColorStop(1, "#b5446e");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, ART_W, ART_H);

  // A checker grid makes pan/zoom legible.
  const cell = 80;
  ctx.fillStyle = "rgba(255,255,255,0.06)";
  for (let y = 0; y < ART_H; y += cell) {
    for (let x = 0; x < ART_W; x += cell) {
      if (((x / cell + y / cell) & 1) === 0) ctx.fillRect(x, y, cell, cell);
    }
  }

  ctx.strokeStyle = "rgba(255,255,255,0.5)";
  ctx.lineWidth = 4;
  ctx.strokeRect(2, 2, ART_W - 4, ART_H - 4);

  const image = ctx.getImageData(0, 0, ART_W, ART_H);
  return { image, x: 0, y: 0, width: ART_W, height: ART_H };
}

const tile = makeTile();

// ---------------------------------------------------------------------------
// A "text layer" living INSIDE the artboard (artboard-local coordinates). It is
// drawn onto the canvas in world space, so it scales with zoom like real canvas
// content. Its bounding box is what the floating size-control anchors to.
// ---------------------------------------------------------------------------

interface TextLayerState {
  content: string;
  x: number;
  y: number;
  fontSize: number;
}

interface TextDragState {
  startPointer: { x: number; y: number };
  startText: TextLayerState;
}

const initialTextLayer: TextLayerState = {
  content: "Edit me",
  // Top-left of the text in artboard-local pixels.
  x: 260,
  y: 330,
  fontSize: 150, // artboard pixels
};

const measureCtx = document.createElement("canvas").getContext("2d")!;

function textFont(sizePx: number): string {
  return `bold ${sizePx}px system-ui, sans-serif`;
}

// The text's bounding box in artboard-local coordinates — the same shape a real
// layer's `bounds` would have, and exactly what AnchorTarget consumes.
function textBounds() {
  measureCtx.font = textFont(textLayer.fontSize);
  const width = measureCtx.measureText(textLayer.content).width;
  const height = textLayer.fontSize * 1.0; // rough cap height for the demo
  return { x: textLayer.x, y: textLayer.y, width, height };
}

function textWorldBounds(text: TextLayerState = textLayer) {
  measureCtx.font = textFont(text.fontSize);
  const width = measureCtx.measureText(text.content).width;
  const height = text.fontSize * 1.0;
  return {
    x: artboard.worldX + text.x,
    y: artboard.worldY + text.y,
    width,
    height,
  };
}

function isPointInText(worldPoint: { x: number; y: number }) {
  const b = textWorldBounds();
  return (
    worldPoint.x >= b.x &&
    worldPoint.x <= b.x + b.width &&
    worldPoint.y >= b.y &&
    worldPoint.y <= b.y + b.height
  );
}

function snapTextPosition(nextText: TextLayerState) {
  const fit = fitReference();
  const transform = buildTransform(camera, screen, fit);
  const threshold = 8 / transform.scale;
  const bounds = textWorldBounds(nextText);
  const guides = computeSnapGuides({
    camera,
    screen,
    fit,
    artboards: [artboard],
    radiusPx: 96,
  });
  const movingX = [bounds.x, bounds.x + bounds.width / 2, bounds.x + bounds.width];
  const movingY = [bounds.y, bounds.y + bounds.height / 2, bounds.y + bounds.height];
  let snappedText = { ...nextText };
  const activeGuides: SnapGuide[] = [];

  let bestX: { delta: number; guide: SnapGuide; distance: number } | null = null;
  let bestY: { delta: number; guide: SnapGuide; distance: number } | null = null;

  for (const guide of guides) {
    const values = guide.axis === "x" ? movingX : movingY;
    for (const value of values) {
      const delta = guide.value - value;
      const distance = Math.abs(delta);
      if (distance > threshold) continue;
      if (guide.axis === "x" && (!bestX || distance < bestX.distance)) {
        bestX = { delta, guide, distance };
      } else if (guide.axis === "y" && (!bestY || distance < bestY.distance)) {
        bestY = { delta, guide, distance };
      }
    }
  }

  if (bestX) {
    snappedText = { ...snappedText, x: snappedText.x + bestX.delta };
    activeGuides.push(bestX.guide);
  }
  if (bestY) {
    snappedText = { ...snappedText, y: snappedText.y + bestY.delta };
    activeGuides.push(bestY.guide);
  }

  return { text: snappedText, guides: activeGuides };
}

// Draw the text onto the canvas at the current transform (screen space).
function drawText(t: WorldTransform) {
  const b = textBounds();
  const tl = worldToScreen(artboard.worldX + b.x, artboard.worldY + b.y, t);
  ctx.save();
  ctx.font = textFont(textLayer.fontSize * t.scale);
  ctx.textBaseline = "top";
  ctx.fillStyle = "#fff";
  ctx.fillText(textLayer.content, tl.x, tl.y);
  // Faint bounding box so you can see what the control is anchored to.
  ctx.strokeStyle = "rgba(96,165,250,0.9)";
  ctx.lineWidth = 1.5;
  ctx.strokeRect(tl.x, tl.y, b.width * t.scale, b.height * t.scale);
  ctx.restore();
}

// ---------------------------------------------------------------------------
// Camera state. centerX/centerY is the world point shown at screen center.
// ---------------------------------------------------------------------------

// This example uses free, unbounded panning (infinite-canvas feel) — the camera
// center moves wherever you drag. The library also ships `clampCamera`, which
// keeps the view inside the fit reference (the photo-editor behavior, where you
// can't scroll past the image); we deliberately don't use it here.
let camera: ViewportCamera = {
  centerX: initialArtboard.worldX + initialArtboard.width / 2,
  centerY: initialArtboard.worldY + initialArtboard.height / 2,
  zoom: 1,
};

const canvas = document.getElementById("stage") as HTMLCanvasElement;
const ctx = canvas.getContext("2d")!;
const stat = document.getElementById("stat")!;

// ---------------------------------------------------------------------------
// Freehand drawing: strokes live directly in world space, not inside an
// artboard. Pointer samples are converted with screenToWorld, then simplified
// and smoothed into cubic Bezier segments by the library.
// ---------------------------------------------------------------------------

const freehandOptions = {
  minDistance: 1,
  simplifyTolerance: 0.45,
  simplifyWidthTolerance: 0.6,
  smoothing: 1,
  velocityWidth: {
    minWidth: 6,
    maxWidth: 22,
    scale: 18,
    smoothing: 0.82,
  },
  style: {
    color: "#f8d66d",
    width: 12,
    opacity: 0.95,
  },
};

const ydoc = new Y.Doc();
const yStrokes = ydoc.getArray<FreehandStroke>("strokes");
const yText = ydoc.getMap<TextLayerState[keyof TextLayerState]>("text");
const yArtboard = ydoc.getMap<number>("artboard");
yArtboard.set("worldX", initialArtboard.worldX);
yArtboard.set("worldY", initialArtboard.worldY);
yArtboard.set("width", initialArtboard.width);
yArtboard.set("height", initialArtboard.height);
yText.set("content", initialTextLayer.content);
yText.set("x", initialTextLayer.x);
yText.set("y", initialTextLayer.y);
yText.set("fontSize", initialTextLayer.fontSize);

const undoManager = new Y.UndoManager([yStrokes, yText, yArtboard], { captureTimeout: 30_000 });

let strokes: FreehandStroke[] = yStrokes.toArray();
artboard = readArtboard();
let textLayer = readTextLayer();
let activeStrokeBuilder: FreehandStrokeBuilder | null = null;
let draftStroke: FreehandStroke | null = null;
let activeTextDrag: TextDragState | null = null;
let activeSnapGuides: SnapGuide[] = [];

function readArtboard(): Artboard {
  return {
    worldX: Number(yArtboard.get("worldX") ?? initialArtboard.worldX),
    worldY: Number(yArtboard.get("worldY") ?? initialArtboard.worldY),
    width: Number(yArtboard.get("width") ?? initialArtboard.width),
    height: Number(yArtboard.get("height") ?? initialArtboard.height),
  };
}

function readTextLayer(): TextLayerState {
  return {
    content: String(yText.get("content") ?? initialTextLayer.content),
    x: Number(yText.get("x") ?? initialTextLayer.x),
    y: Number(yText.get("y") ?? initialTextLayer.y),
    fontSize: Number(yText.get("fontSize") ?? initialTextLayer.fontSize),
  };
}

function syncCanvasState() {
  strokes = yStrokes.toArray();
  artboard = readArtboard();
  textLayer = readTextLayer();
  refreshAnchor();
  queueMicrotask(updateUndoRedoControls);
  draw();
}

yStrokes.observe(syncCanvasState);
yText.observe(syncCanvasState);
yArtboard.observe(syncCanvasState);

// ---------------------------------------------------------------------------
// Overlay anchor: a floating size control glued to the text's bounding box.
// It keeps a constant screen size while you pan/zoom, and re-targets whenever
// the bounds change. This is the new @shade/viewport primitive in action.
// ---------------------------------------------------------------------------

const anchors = createAnchorLayer();
document.body.appendChild(anchors.root);

const sizeControl = anchors.add(
  { artboard, ...textBounds() },
  {
    placement: "top",
    offset: { x: 0, y: -10 }, // 10px gap above the box
    hideWhenOffscreen: true,
    className: "size-control",
  },
);

function bumpFontSize(delta: number) {
  undoManager.stopCapturing();
  ydoc.transact(() => {
    yText.set("fontSize", Math.max(24, Math.min(400, textLayer.fontSize + delta)));
  });
  undoManager.stopCapturing();
}

// Build the control's contents once.
sizeControl.element.innerHTML = `
  <button data-act="dec" title="Smaller">A−</button>
  <span data-role="label"></span>
  <button data-act="inc" title="Larger">A+</button>`;
const sizeLabel = sizeControl.element.querySelector("[data-role=label]")!;
sizeControl.element.addEventListener("click", (e) => {
  const act = (e.target as HTMLElement).closest("button")?.dataset.act;
  if (act === "inc") bumpFontSize(10);
  else if (act === "dec") bumpFontSize(-10);
});

// Keep the control pointed at the current bounds and refresh its label.
function refreshAnchor() {
  sizeControl.setTarget({ artboard, ...textBounds() });
  sizeLabel.textContent = `${Math.round(textLayer.fontSize)} px`;
}
refreshAnchor();

let screen: ScreenSize = { width: 0, height: 0 };
let dpr = 1;

function resize() {
  dpr = window.devicePixelRatio || 1;
  screen = { width: window.innerWidth, height: window.innerHeight };
  canvas.width = Math.round(screen.width * dpr);
  canvas.height = Math.round(screen.height * dpr);
  canvas.style.width = `${screen.width}px`;
  canvas.style.height = `${screen.height}px`;
  draw();
}

function draw() {
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, screen.width, screen.height);

  const fit = fitReference();
  const t = buildTransform(camera, screen, fit);
  compositeArtboard(ctx, artboard, tile, null, t);
  for (const stroke of strokes) drawFreehandStroke(ctx, stroke, t);
  if (draftStroke) drawFreehandStroke(ctx, draftStroke, t);
  drawText(t);
  drawSnapGuides(ctx, activeSnapGuides, t, screen);
  // Reposition the floating control for the new transform.
  anchors.sync(t);

  const fitScale = computeFitScale(screen, fit);
  stat.textContent =
    `zoom ${camera.zoom.toFixed(2)}× · ` +
    `${Math.round(t.scale * 100) / 100} px/world · ` +
    `center ${camera.centerX.toFixed(0)}, ${camera.centerY.toFixed(0)} · ` +
    `fit ${fitScale.toFixed(3)}`;

  if (brushOn) updateBrushCursor(t.scale);
}

const MIN_ZOOM = 0.2;
const MAX_ZOOM = 20;

function panCameraByScreenDelta(dxPx: number, dyPx: number) {
  const t = buildTransform(camera, screen, fitReference());
  camera = {
    zoom: camera.zoom,
    centerX: camera.centerX + dxPx / t.scale,
    centerY: camera.centerY + dyPx / t.scale,
  };
  draw();
}

function zoomCameraAt(clientX: number, clientY: number, zoom: number) {
  const fit = fitReference();
  const before = buildTransform(camera, screen, fit);
  const anchor = screenToWorld(clientX, clientY, before);
  const nextZoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, zoom));
  const fitScale = computeFitScale(screen, fit);
  const newScale = fitScale * nextZoom;

  camera = {
    zoom: nextZoom,
    centerX: anchor.x - (clientX - screen.width / 2) / newScale,
    centerY: anchor.y - (clientY - screen.height / 2) / newScale,
  };
  draw();
}

// ---------------------------------------------------------------------------
// Pointer interactions: brush/text use direct pointer drags; viewport navigation
// uses two-finger trackpad gestures or two touch pointers.
// ---------------------------------------------------------------------------

const touchPointers = new Map<number, PointerEvent>();
let lastTouchGesture:
  | { centerX: number; centerY: number; distance: number; zoom: number }
  | null = null;
let touchGestureActive = false;
let activeCanvasPointerId: number | null = null;

function pointerWorld(e: PointerEvent) {
  return screenToWorld(e.clientX, e.clientY, buildTransform(camera, screen, fitReference()));
}

function touchGestureState() {
  const pointers = Array.from(touchPointers.values());
  if (pointers.length < 2) return null;

  const [a, b] = pointers;
  const centerX = (a.clientX + b.clientX) / 2;
  const centerY = (a.clientY + b.clientY) / 2;
  const distance = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
  return { centerX, centerY, distance };
}

function captureCanvasPointer(e: PointerEvent) {
  canvas.setPointerCapture(e.pointerId);
  activeCanvasPointerId = e.pointerId;
}

function releaseActiveCanvasPointer() {
  if (activeCanvasPointerId === null) return;
  if (canvas.hasPointerCapture(activeCanvasPointerId)) {
    canvas.releasePointerCapture(activeCanvasPointerId);
  }
  activeCanvasPointerId = null;
}

function cancelCanvasDragForCameraGesture() {
  const hadDraft = activeStrokeBuilder !== null || draftStroke !== null || activeTextDrag !== null;
  activeStrokeBuilder = null;
  draftStroke = null;
  activeTextDrag = null;
  activeSnapGuides = [];
  undoManager.stopCapturing();
  releaseActiveCanvasPointer();
  if (hadDraft) draw();
}

function beginTouchPointer(e: PointerEvent) {
  if (e.pointerType !== "touch") return;

  touchPointers.set(e.pointerId, e);
  if (touchPointers.size < 2) return;

  const gesture = touchGestureState();
  if (gesture) {
    touchGestureActive = true;
    lastTouchGesture = { ...gesture, zoom: camera.zoom };
    cancelCanvasDragForCameraGesture();
  }
  e.preventDefault();
  e.stopPropagation();
}

function moveTouchPointer(e: PointerEvent) {
  if (e.pointerType !== "touch" || !touchPointers.has(e.pointerId)) return;

  touchPointers.set(e.pointerId, e);
  const gesture = touchGestureState();
  if (!gesture || !touchGestureActive || !lastTouchGesture) return;

  e.preventDefault();
  e.stopPropagation();
  panCameraByScreenDelta(
    lastTouchGesture.centerX - gesture.centerX,
    lastTouchGesture.centerY - gesture.centerY,
  );
  zoomCameraAt(
    gesture.centerX,
    gesture.centerY,
    lastTouchGesture.zoom * (gesture.distance / lastTouchGesture.distance),
  );
  lastTouchGesture = { ...gesture, zoom: camera.zoom };
}

function endTouchPointer(e: PointerEvent) {
  if (e.pointerType !== "touch" || !touchPointers.has(e.pointerId)) return;

  const wasGestureActive = touchGestureActive;
  touchPointers.delete(e.pointerId);
  if (touchPointers.size >= 2) {
    const gesture = touchGestureState();
    lastTouchGesture = gesture ? { ...gesture, zoom: camera.zoom } : null;
  } else {
    touchGestureActive = false;
    lastTouchGesture = null;
  }

  if (wasGestureActive) {
    e.preventDefault();
    e.stopPropagation();
  }
}

window.addEventListener("pointerdown", beginTouchPointer, { capture: true, passive: false });
window.addEventListener("pointermove", moveTouchPointer, { capture: true, passive: false });
window.addEventListener("pointerup", endTouchPointer, { capture: true, passive: false });
window.addEventListener("pointercancel", endTouchPointer, { capture: true, passive: false });

canvas.addEventListener("pointerdown", (e) => {
  if (brushOn) {
    activeStrokeBuilder = createFreehandStrokeBuilder(freehandOptions);
    draftStroke = activeStrokeBuilder.startAt({
      ...pointerWorld(e),
      pressure: e.pressure || 1,
      time: e.timeStamp,
    });
    captureCanvasPointer(e);
    draw();
    return;
  }

  const world = pointerWorld(e);
  if (isPointInText(world)) {
    undoManager.stopCapturing();
    activeTextDrag = {
      startPointer: world,
      startText: { ...textLayer },
    };
    activeSnapGuides = [];
    captureCanvasPointer(e);
    draw();
  }
});

canvas.addEventListener("pointermove", (e) => {
  if (activeStrokeBuilder) {
    draftStroke = activeStrokeBuilder.addPoint({
      ...pointerWorld(e),
      pressure: e.pressure || 1,
      time: e.timeStamp,
    });
    draw();
    return;
  }

  if (activeTextDrag) {
    const world = pointerWorld(e);
    const nextText = {
      ...activeTextDrag.startText,
      x: activeTextDrag.startText.x + world.x - activeTextDrag.startPointer.x,
      y: activeTextDrag.startText.y + world.y - activeTextDrag.startPointer.y,
    };
    const snapped = snapTextPosition(nextText);
    activeSnapGuides = snapped.guides;
    ydoc.transact(() => {
      yText.set("x", snapped.text.x);
      yText.set("y", snapped.text.y);
    });
    return;
  }
});

function endDrag(e: PointerEvent) {
  if (activeStrokeBuilder) {
    const stroke = activeStrokeBuilder.finish();
    activeStrokeBuilder = null;
    draftStroke = null;
    if (stroke.points.length > 0) {
      ydoc.transact(() => {
        yStrokes.push([stroke]);
      });
      undoManager.stopCapturing();
    }
    releaseActiveCanvasPointer();
    draw();
    return;
  }

  if (activeTextDrag) {
    activeTextDrag = null;
    activeSnapGuides = [];
    undoManager.stopCapturing();
    releaseActiveCanvasPointer();
    draw();
  }
}
canvas.addEventListener("pointerup", endDrag);
canvas.addEventListener("pointercancel", endDrag);

// ---------------------------------------------------------------------------
// Trackpad gestures: two-finger wheel pans; browser pinch wheel zooms around
// the cursor.
// ---------------------------------------------------------------------------

function handleViewportWheel(e: WheelEvent) {
  e.preventDefault();
  if (e.ctrlKey || e.metaKey) {
    zoomCameraAt(e.clientX, e.clientY, camera.zoom * Math.exp(-e.deltaY * 0.01));
  } else {
    panCameraByScreenDelta(e.deltaX, e.deltaY);
  }
}

function preventNativeViewportGesture(e: Event) {
  e.preventDefault();
}

window.addEventListener(
  "wheel",
  handleViewportWheel,
  { capture: true, passive: false },
);
window.addEventListener("gesturestart", preventNativeViewportGesture, { passive: false });
window.addEventListener("gesturechange", preventNativeViewportGesture, { passive: false });
window.addEventListener("gestureend", preventNativeViewportGesture, { passive: false });

// ---------------------------------------------------------------------------
// Brush cursor toggle — demonstrates makeBrushCursor scaling with zoom.
// ---------------------------------------------------------------------------

const BRUSH_RADIUS = 40; // world units
let brushOn = false;

function updateBrushCursor(screenScale: number) {
  canvas.style.cursor = makeBrushCursor(BRUSH_RADIUS, screenScale);
}

function refreshCanvasCursor() {
  if (brushOn) {
    updateBrushCursor(buildTransform(camera, screen, fitReference()).scale);
  } else {
    canvas.style.cursor = "";
  }
}

// ---------------------------------------------------------------------------
// Controls.
// ---------------------------------------------------------------------------

const undoBtn = document.getElementById("undo") as HTMLButtonElement;
const redoBtn = document.getElementById("redo") as HTMLButtonElement;

function updateUndoRedoControls() {
  undoBtn.disabled = undoManager.undoStack.length === 0;
  redoBtn.disabled = undoManager.redoStack.length === 0;
}

undoBtn.addEventListener("click", () => {
  undoManager.undo();
});

redoBtn.addEventListener("click", () => {
  undoManager.redo();
});

document.addEventListener("keydown", (e) => {
  const mod = e.metaKey || e.ctrlKey;
  if (!mod) return;

  const key = e.key.toLowerCase();
  if (key === "z" && e.shiftKey) {
    e.preventDefault();
    undoManager.redo();
  } else if (key === "z") {
    e.preventDefault();
    undoManager.undo();
  } else if (key === "y") {
    e.preventDefault();
    undoManager.redo();
  }
});

document.getElementById("fit")!.addEventListener("click", () => {
  const fit = fitReference();
  camera = { zoom: 1, centerX: fit.x + fit.width / 2, centerY: fit.y + fit.height / 2 };
  draw();
});

document.getElementById("reset")!.addEventListener("click", () => {
  // 1:1 — one image pixel per screen pixel (zoom = 1 / fitScale).
  const fit = fitReference();
  const fitScale = computeFitScale(screen, fit);
  camera = {
    zoom: 1 / fitScale,
    centerX: fit.x + fit.width / 2,
    centerY: fit.y + fit.height / 2,
  };
  draw();
});

const brushBtn = document.getElementById("brush") as HTMLButtonElement;
brushBtn.addEventListener("click", () => {
  brushOn = !brushOn;
  brushBtn.setAttribute("aria-pressed", String(brushOn));
  refreshCanvasCursor();
});

window.addEventListener("resize", resize);
updateUndoRedoControls();
resize();
