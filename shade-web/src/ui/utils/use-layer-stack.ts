import { createRoot } from "solid-js";
import { onChannelMessage } from "../bridge/channel";
import * as bridge from "../bridge/index";
import type {
  ArtboardBackgroundColor,
  ColorWheelValues,
  CurveControlPoint,
  GradientMaskParams,
  ImageTransformValues,
  TextStylePatch,
  TextTransformValues,
} from "../types";
import {
  type FrameRect,
  fullCanvasFrame,
  type LayerInfo,
  resolveSelectedLayerIdx,
  resolveSelectedLayerPart,
  setSelectedArtboardBackground,
  setSelectedArtboardFrame,
  setState,
  state,
} from "./editor-store";
import { useOpenImage } from "./use-open-image";

// ── Reactive stack sync ─────────────────────────────────────────────────────

interface LayerStackInfoLike {
  layers: LayerInfo[];
  canvas_width: number;
  canvas_height: number;
  frame?: FrameRect | null;
  background_color?: ArtboardBackgroundColor | null;
  generation: number;
}

function applyLayerStackInfo(info: LayerStackInfoLike) {
  const layers = info.layers;
  const selectedLayerIdx =
    layers.length === 0 ? -1 : resolveSelectedLayerIdx(layers, state.selectedLayerIdx);
  const hasEditorContent = layers.length > 0 || state.artboards.length > 0;
  setState({
    layers,
    canvasWidth: hasEditorContent ? info.canvas_width : 0,
    canvasHeight: hasEditorContent ? info.canvas_height : 0,
    previewContentVersion: info.generation,
    selectedLayerIdx,
    selectedLayerPart: resolveSelectedLayerPart(
      layers,
      state.selectedLayerIdx,
      selectedLayerIdx,
      state.selectedLayerPart,
    ),
  });
  // The engine owns the frame; mirror it onto the selected artboard.
  if (hasEditorContent && info.canvas_width > 0 && info.canvas_height > 0) {
    setSelectedArtboardFrame(
      info.frame ?? fullCanvasFrame(info.canvas_width, info.canvas_height),
    );
    setSelectedArtboardBackground(info.background_color ?? null);
  }
}

async function refresh(): Promise<void> {
  const info = await bridge.getLayerStack();
  applyLayerStackInfo(info as unknown as LayerStackInfoLike);
}

createRoot(() => {
  // Subscribe to authoritative layer-stack pushes from the engine. Every
  // mutation broadcasts a `layer_stack_snapshot` after it is applied, so the
  // store and preview reflect the post-mutation state even when the worker
  // finishes a mutation (e.g. one that awaits IndexedDB) after the caller's
  // own refresh.
  onChannelMessage("layer_stack_snapshot", (msg) => {
    applyLayerStackInfo(msg.stack as LayerStackInfoLike);
    void useOpenImage().refreshPreview();
  });
});

// ── Edit batching ──────────────────────────────────────────────────────────

let pendingEdits = new Map<string, Record<string, unknown>>();
let editFlushPromise: Promise<void> | null = null;
let editFlushWaiters: Array<{ resolve: () => void; reject: (error: unknown) => void }> =
  [];

function getEditKey(params: Record<string, unknown>) {
  const layerIdx = params.layer_idx;
  const op = params.op;
  if (typeof layerIdx !== "number") {
    throw new Error("edit batching requires a numeric layer_idx");
  }
  if (typeof op !== "string" || op.length === 0) {
    throw new Error("edit batching requires a string op");
  }
  return `${layerIdx}:${op}`;
}

function nextAnimationFrame() {
  return new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
}

async function flushPendingEdits() {
  await nextAnimationFrame();
  const batch = [...pendingEdits.values()];
  pendingEdits = new Map();
  if (batch.length === 0) return;
  for (const params of batch) {
    await bridge.applyEdit(params);
  }
  setState("previewContentVersion", (version) => version + 1);
  await useOpenImage().refreshPreview();
  if (pendingEdits.size > 0) {
    await flushPendingEdits();
  }
}

function queueEdit(params: Record<string, unknown>) {
  const key = getEditKey(params);
  const current = pendingEdits.get(key);
  pendingEdits.set(key, current ? { ...current, ...params } : params);
  const completion = new Promise<void>((resolve, reject) => {
    editFlushWaiters.push({ resolve, reject });
  });
  if (editFlushPromise) return completion;
  editFlushPromise = (async () => {
    try {
      await flushPendingEdits();
      const waiters = editFlushWaiters;
      editFlushWaiters = [];
      for (const waiter of waiters) waiter.resolve();
    } catch (error) {
      const waiters = editFlushWaiters;
      editFlushWaiters = [];
      for (const waiter of waiters) waiter.reject(error);
    } finally {
      editFlushPromise = null;
    }
  })();
  return completion;
}

// ── Optimistic store mutations ─────────────────────────────────────────────

function getEmptyAdjustments(): NonNullable<LayerInfo["adjustments"]> {
  return {
    tone: null,
    curves: null,
    ls_curve: null,
    color: null,
    vignette: null,
    sharpen: null,
    grain: null,
    glow: null,
    hsl: null,
    denoise: null,
  };
}

async function runLayerMutation(work: () => Promise<unknown>) {
  await work();
  await refresh();
  await useOpenImage().refreshPreview();
}

function applyAdjustmentLayerEdit(layerIdx: number, params: Record<string, unknown>) {
  const adjustments = state.layers[layerIdx]?.adjustments ?? getEmptyAdjustments();
  switch (params.op) {
    case "tone":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        tone: {
          exposure: params.exposure as number,
          contrast: params.contrast as number,
          blacks: params.blacks as number,
          whites: params.whites as number,
          highlights: params.highlights as number,
          shadows: params.shadows as number,
          gamma: params.gamma as number,
        },
      });
      return;
    case "color":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        color: {
          saturation: params.saturation as number,
          vibrancy: params.vibrancy as number,
          temperature: params.temperature as number,
          tint: params.tint as number,
          lift: params.color_lift as ColorWheelValues,
          gamma: params.color_gamma as ColorWheelValues,
          gain: params.color_gain as ColorWheelValues,
        },
      });
      return;
    case "curves":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        curves: {
          lut_r: adjustments.curves?.lut_r ?? [],
          lut_g: adjustments.curves?.lut_g ?? [],
          lut_b: adjustments.curves?.lut_b ?? [],
          lut_master: adjustments.curves?.lut_master ?? [],
          per_channel: adjustments.curves?.per_channel ?? false,
          control_points: params.curve_points as CurveControlPoint[] | undefined,
        },
      });
      return;
    case "ls_curve":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        ls_curve: {
          lut: adjustments.ls_curve?.lut ?? [],
          control_points: params.curve_points as CurveControlPoint[] | undefined,
        },
      });
      return;
    case "vignette":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        vignette: { amount: params.vignette_amount as number },
      });
      return;
    case "sharpen":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        sharpen: { amount: params.sharpen_amount as number },
      });
      return;
    case "grain":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        grain: {
          amount: params.grain_amount as number,
          size: params.grain_size as number,
        },
      });
      return;
    case "glow":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        glow: { amount: params.glow_amount as number },
      });
      return;
    case "hsl":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        hsl: {
          red_hue: params.red_hue as number,
          red_sat: params.red_sat as number,
          red_lum: params.red_lum as number,
          green_hue: params.green_hue as number,
          green_sat: params.green_sat as number,
          green_lum: params.green_lum as number,
          blue_hue: params.blue_hue as number,
          blue_sat: params.blue_sat as number,
          blue_lum: params.blue_lum as number,
        },
      });
      return;
    case "denoise":
      setState("layers", layerIdx, "adjustments", {
        ...adjustments,
        denoise: {
          luma_strength: params.denoise_luma_strength as number,
          chroma_strength: params.denoise_chroma_strength as number,
          mode: (params.denoise_mode as number | undefined) ?? 0,
        },
      });
      return;
    default:
      throw new Error(`unknown edit op: ${String(params.op)}`);
  }
}

/** Index of layer `idx` after the `blockLen` entries ending at `fromIdx`
 * (a group header carries its members) moved before the entry at `toIdx`. */
function getMovedLayerIndex(idx: number, fromIdx: number, toIdx: number, blockLen = 1) {
  const start = fromIdx - blockLen + 1;
  const insert = toIdx > start ? toIdx - blockLen : toIdx;
  if (idx >= start && idx <= fromIdx) return insert + (idx - start);
  const shifted = idx > fromIdx ? idx - blockLen : idx;
  return shifted >= insert ? shifted + blockLen : shifted;
}

/** Entries a move of `idx` carries: a group header with its members. */
function layerBlockLength(idx: number) {
  if (state.layers[idx]?.kind !== "group") return 1;
  let start = idx;
  while (start > 0 && state.layers[start - 1]?.grouped) start -= 1;
  return idx - start + 1;
}

// ── Operations ─────────────────────────────────────────────────────────────

function select(idx: number) {
  if (idx === state.selectedLayerIdx && state.selectedLayerPart === "layer") return;
  setState({ selectedLayerIdx: idx, selectedLayerPart: "layer" });
}

function selectMask(idx: number) {
  if (!state.layers[idx]?.has_mask) {
    throw new Error("mask selection requires a masked layer");
  }
  if (idx === state.selectedLayerIdx && state.selectedLayerPart === "mask") return;
  setState({ selectedLayerIdx: idx, selectedLayerPart: "mask" });
}

async function setVisible(idx: number, visible: boolean) {
  await runLayerMutation(() => bridge.setLayerVisible(idx, visible));
}

async function setOpacity(idx: number, opacity: number) {
  await runLayerMutation(() => bridge.setLayerOpacity(idx, opacity));
}

async function renameLayer(idx: number, name: string | null) {
  if (idx < 0 || idx >= state.layers.length) {
    throw new Error("layer index is out of bounds");
  }
  await bridge.renameLayer(idx, name);
  await refresh();
}

async function deleteLayer(idx: number) {
  const deletedSelectedLayer = idx === state.selectedLayerIdx;
  await bridge.deleteLayer(idx);
  await refresh();
  if (deletedSelectedLayer) {
    setState("selectedLayerPart", "layer");
  }
  if (state.layers.length === 0) {
    useOpenImage().clearPreviewTiles();
  }
  await useOpenImage().refreshPreview();
}

async function applyEdit(params: Record<string, unknown>) {
  const layerIdx = params.layer_idx;
  if (typeof layerIdx !== "number") {
    throw new Error("applyEdit requires a numeric layer_idx");
  }
  const layer = state.layers[layerIdx];
  if (!layer) {
    throw new Error("applyEdit target layer is out of bounds");
  }
  if (layer.kind !== "adjustment") {
    throw new Error("applyEdit target layer must be an adjustment layer");
  }
  applyAdjustmentLayerEdit(layerIdx, params);
  await queueEdit(params);
}

async function applyGradientMask(params: GradientMaskParams) {
  await runLayerMutation(() => bridge.applyGradientMask(params));
  selectMask(params.layer_idx);
}

async function removeMask(idx: number) {
  await runLayerMutation(() => bridge.removeMask(idx));
  if (idx === state.selectedLayerIdx && state.selectedLayerPart === "mask") {
    select(idx);
  }
}

async function setMaskInverted(idx: number, inverted: boolean) {
  await runLayerMutation(() => bridge.setMaskInverted(idx, inverted));
}

// Unlike gradient masks (whose drag handles require the mask part to be
// selected), brush masks are painted via the mask brush tool with the parent
// layer selected, so creation deliberately leaves the selection untouched.
async function createBrushMask(idx: number) {
  await runLayerMutation(() => bridge.createBrushMask(idx));
}

async function stampBrushMask(
  layerIdx: number,
  cx: number,
  cy: number,
  radius: number,
  softness: number,
  erase: boolean,
) {
  await bridge.stampBrushMask(layerIdx, cx, cy, radius, softness, erase);
}

async function addLayer(kind: string, position: number) {
  await bridge.addLayer(kind);
  // Rust always appends the new layer, then broadcasts the new stack via
  // LayerStackSnapshot. The bridge mutation awaits the snapshot before
  // resolving, so state.layers is up-to-date here.
  await refresh();
  if (position < 0 || position > state.layers.length) {
    throw new Error("layer insertion position is out of bounds");
  }
  let idx = state.layers.length - 1;
  if (idx < 0) {
    throw new Error("new layer could not be resolved after insertion");
  }
  if (idx !== position) {
    await bridge.moveLayer(idx, position);
    await refresh();
    idx = getMovedLayerIndex(idx, idx, position);
  }
  setState("selectedLayerIdx", idx);
  setState("selectedLayerPart", "layer");
  await useOpenImage().refreshPreview();
  return idx;
}

async function moveLayer(fromIdx: number, toIdx: number) {
  if (fromIdx < 0 || fromIdx >= state.layers.length) {
    throw new Error("source layer index is out of bounds");
  }
  if (toIdx < 0 || toIdx > state.layers.length) {
    throw new Error("target layer index is out of bounds");
  }
  const blockLen = layerBlockLength(fromIdx);
  if (toIdx >= fromIdx - blockLen + 1 && toIdx <= fromIdx + 1) return;
  const above = state.layers[toIdx];
  const below = state.layers[toIdx - 1];
  const insideGroup = above?.kind === "group" || (!!above?.grouped && !!below?.grouped);
  // Groups don't nest; the core refuses this move.
  if (state.layers[fromIdx]?.kind === "group" && insideGroup) return;
  const selectedLayerPart = state.selectedLayerPart;
  const selectedIdx = state.selectedLayerIdx;
  await bridge.moveLayer(fromIdx, toIdx);
  await refresh();
  if (selectedIdx >= 0) {
    setState({
      selectedLayerIdx: getMovedLayerIndex(selectedIdx, fromIdx, toIdx, blockLen),
      selectedLayerPart,
    });
  }
  await useOpenImage().refreshPreview();
}

async function groupLayer(idx: number) {
  await bridge.groupLayer(idx);
  await refresh();
  // The header lands directly above the grouped layer.
  setState({ selectedLayerIdx: idx + 1, selectedLayerPart: "layer" });
}

async function ungroup(groupIdx: number) {
  await bridge.ungroup(groupIdx);
  await refresh();
  setState({ selectedLayerIdx: groupIdx - 1, selectedLayerPart: "layer" });
  await useOpenImage().refreshPreview();
}

async function setGroupCollapsed(groupIdx: number, collapsed: boolean) {
  await bridge.setGroupCollapsed(groupIdx, collapsed);
  await refresh();
}

async function loadPreset(name: string) {
  await bridge.loadPreset(name);
  await refresh();
  await useOpenImage().refreshPreview();
}

async function applyPresetSnapshot(name: string) {
  const snapshot = await bridge.applyPresetSnapshot(name);
  await refresh();
  await useOpenImage().refreshPreview();
  return snapshot;
}

async function loadSnapshot(id: string) {
  await bridge.loadSnapshot(id);
  await refresh();
  await useOpenImage().refreshPreview();
}

async function addTextLayer(
  content: string,
  fontId: number,
  sizePx: number,
  position: number,
) {
  await bridge.addTextLayer(content, fontId, sizePx);
  await refresh();
  if (position < 0 || position > state.layers.length) {
    throw new Error("layer insertion position is out of bounds");
  }
  let idx = state.layers.length - 1;
  if (idx < 0) {
    throw new Error("new layer could not be resolved after insertion");
  }
  if (idx !== position) {
    await bridge.moveLayer(idx, position);
    await refresh();
    idx = getMovedLayerIndex(idx, idx, position);
  }
  setState("selectedLayerIdx", idx);
  await useOpenImage().refreshPreview();
  return idx;
}

async function updateTextContent(layerIdx: number, content: string) {
  await runLayerMutation(() => bridge.updateTextContent(layerIdx, content));
}

async function updateTextStyle(layerIdx: number, patch: TextStylePatch) {
  await runLayerMutation(() => bridge.updateTextStyle(layerIdx, patch));
}

async function setTextTransform(layerIdx: number, transform: TextTransformValues) {
  await runLayerMutation(() => bridge.setTextTransform(layerIdx, transform));
}

async function setImageTransform(layerIdx: number, transform: ImageTransformValues) {
  await runLayerMutation(() => bridge.setImageTransform(layerIdx, transform));
}

async function undo() {
  await runLayerMutation(() => bridge.undo());
}

async function redo() {
  await runLayerMutation(() => bridge.redo());
}

/** Commit the document output frame (crop / canvas bounds). */
async function setFrame(frame: FrameRect) {
  // Optimistic update so the artboard tracks immediately; refresh() reconciles
  // with the backend-normalized value.
  setSelectedArtboardFrame(frame);
  await runLayerMutation(() => bridge.setFrame(frame));
}

async function setArtboardBackground(color: ArtboardBackgroundColor | null) {
  setSelectedArtboardBackground(color);
  await runLayerMutation(() => bridge.setArtboardBackground(color));
}

// ── Composable surface ─────────────────────────────────────────────────────

export function useLayerStack() {
  return {
    refresh,
    select,
    selectMask,
    addLayer,
    addTextLayer,
    renameLayer,
    deleteLayer,
    moveLayer,
    groupLayer,
    ungroup,
    setGroupCollapsed,
    setVisible,
    setOpacity,
    applyEdit,
    applyGradientMask,
    removeMask,
    setMaskInverted,
    createBrushMask,
    stampBrushMask,
    endBrushStroke: bridge.endBrushStroke,
    updateTextContent,
    updateTextStyle,
    setTextTransform,
    setImageTransform,
    setFrame,
    setArtboardBackground,
    loadPreset,
    applyPresetSnapshot,
    loadSnapshot,
    undo,
    redo,
  };
}
