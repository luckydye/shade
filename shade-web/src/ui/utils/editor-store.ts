import { createEffect, createSignal } from "solid-js";
import { createStore } from "solid-js/store";
import type { RenderedTile } from "../../viewport/types";
import type {
  AdjustmentValues,
  ArtboardBackgroundColor,
  BlendMode,
  ImageTransformValues,
  LayerId,
  LayerKind,
  MaskParamsInfo,
  TextLayerValues,
} from "../types";
import type { CropAspectRatioPreset } from "./crop-aspect";

export interface LayerInfo {
  id: LayerId;
  kind: LayerKind;
  name?: string | null;
  visible: boolean;
  opacity: number;
  blend_mode?: BlendMode;
  has_mask?: boolean;
  mask_inverted?: boolean;
  mask_params?: MaskParamsInfo | null;
  adjustments?: AdjustmentValues | null;
  transform?: ImageTransformValues | null;
  text?: TextLayerValues | null;
}

/** The document output frame (crop / canvas bounds) in source-image pixel
 * coordinates. Axis-aligned (no rotation). May extend beyond the source image
 * (negative origin or dimensions exceeding the canvas) to expand the canvas
 * with transparent margins. */
export interface FrameRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type ArtboardSource =
  | { kind: "path"; path: string }
  | { kind: "file"; file: File };

export interface ArtboardState {
  id: string;
  title: string;
  worldX: number;
  worldY: number;
  width: number;
  height: number;
  sourceBitDepth: string;
  source: ArtboardSource;
  /** Output frame in source-image coordinates. Defaults to the full image. */
  frame: FrameRect;
  /** UI-space encoded sRGB RGBA fill behind all layers. Null means transparent. */
  backgroundColor: ArtboardBackgroundColor | null;
  activeMediaLibraryId: string | null;
  activeMediaItemId: string | null;
  activeFingerprint: string | null;
  activeMediaModifiedAt: number | null;
  activeMediaRating: number | null;
  activeMediaBaseRating: number | null;
  previewTile: RenderedTile | null;
  backdropTile: RenderedTile | null;
}

export interface EditorState {
  currentView: "media" | "editor";
  activeMediaLibraryId: string | null;
  activeMediaItemId: string | null;
  activeMediaModifiedAt: number | null;
  artboards: ArtboardState[];
  selectedArtboardId: string | null;
  layers: LayerInfo[];
  canvasWidth: number;
  canvasHeight: number;
  sourceBitDepth: string;
  previewDisplayColorSpace: string;
  previewRenderWidth: number;
  previewRenderHeight: number;
  previewContentVersion: number;
  selectedLayerId: LayerId | null;
  /** Index of the selected layer in `layers`, derived from `selectedLayerId`; -1 if none. */
  readonly selectedLayerIdx: number;
  selectedLayerPart: "layer" | "mask";
  isLoading: boolean;
  webgpuAvailable: boolean;
  webgpuReason: string | null;
  loadError: string | null;
  viewportZoom: number;
  viewportCenterX: number;
  viewportCenterY: number;
  viewportScreenWidth: number;
  viewportScreenHeight: number;
  /** In-progress frame edit (while dragging a resize handle); null when idle. */
  frameDraft: FrameRect | null;
  loadingMediaSrc: string | null;
}

export const [state, setState] = createStore<EditorState>({
  currentView: "media",
  activeMediaLibraryId: null,
  activeMediaItemId: null,
  activeMediaModifiedAt: null,
  artboards: [],
  selectedArtboardId: null,
  layers: [],
  canvasWidth: 0,
  canvasHeight: 0,
  sourceBitDepth: "Unknown",
  previewDisplayColorSpace: "Unknown",
  previewRenderWidth: 0,
  previewRenderHeight: 0,
  previewContentVersion: 0,
  selectedLayerId: null,
  get selectedLayerIdx() {
    return this.layers.findIndex((layer: LayerInfo) => layer.id === this.selectedLayerId);
  },
  selectedLayerPart: "layer",
  isLoading: false,
  webgpuAvailable: true,
  webgpuReason: null,
  loadError: null,
  viewportZoom: 1,
  viewportCenterX: 0,
  viewportCenterY: 0,
  viewportScreenWidth: 0,
  viewportScreenHeight: 0,
  frameDraft: null,
  loadingMediaSrc: null,
});

export const [isDrawerOpen, setIsDrawerOpen] = createSignal(false);
export const [isAdjustmentSliderActive, setIsAdjustmentSliderActive] =
  createSignal(false);
export const [activeAdjustmentSliderId, setActiveAdjustmentSliderId] = createSignal<
  string | null
>(null);
export const [viewportToneSample, setViewportToneSample] = createSignal<number | null>(
  null,
);
export const [whiteBalancePickerLayerId, setWhiteBalancePickerLayerId] = createSignal<
  LayerId | null
>(null);
export const [cropAspectRatioPreset, setCropAspectRatioPreset] =
  createSignal<CropAspectRatioPreset>("free");

export function getSelectedArtboard() {
  if (!state.selectedArtboardId) {
    return null;
  }
  return (
    state.artboards.find((artboard) => artboard.id === state.selectedArtboardId) ?? null
  );
}

export function setSelectedArtboardPreviewTile(tile: RenderedTile | null) {
  const artboard = getSelectedArtboard();
  if (!artboard) return;
  setState("artboards", (candidate) => candidate.id === artboard.id, "previewTile", tile);
}

export function setSelectedArtboardBackdropTile(tile: RenderedTile | null) {
  const artboard = getSelectedArtboard();
  if (!artboard) return;
  setState(
    "artboards",
    (candidate) => candidate.id === artboard.id,
    "backdropTile",
    tile,
  );
}

export function moveArtboardBy(id: string, deltaX: number, deltaY: number) {
  const artboard = state.artboards.find((candidate) => candidate.id === id);
  if (!artboard) {
    throw new Error("artboard not found");
  }
  setState("artboards", (candidate) => candidate.id === id, {
    ...artboard,
    worldX: artboard.worldX + deltaX,
    worldY: artboard.worldY + deltaY,
  });
}

/** The selected layer if it still exists, else the topmost adjustment layer, else the top layer. */
export function resolveSelectedLayerId(
  layers: LayerInfo[],
  currentId: LayerId | null,
): LayerId | null {
  if (layers.some((layer) => layer.id === currentId)) {
    return currentId;
  }
  for (let idx = layers.length - 1; idx >= 0; idx -= 1) {
    if (layers[idx].kind === "adjustment") {
      return layers[idx].id;
    }
  }
  return layers.at(-1)?.id ?? null;
}

export function resolveSelectedLayerPart(
  layers: LayerInfo[],
  currentId: LayerId | null,
  nextId: LayerId | null,
  currentPart: EditorState["selectedLayerPart"],
) {
  if (currentPart === "layer") {
    return "layer";
  }
  if (nextId !== currentId) {
    return "layer";
  }
  return layers.find((layer) => layer.id === nextId)?.has_mask ? "mask" : "layer";
}

export function getLayerDefaultName(kind: LayerInfo["kind"]) {
  switch (kind) {
    case "image":
      return "Image";
    case "adjustment":
      return "Adjustment";
    case "text":
      return "Text";
    case "group":
      return "Group";
    default:
      throw new Error(`unknown layer kind: ${String(kind)}`);
  }
}

export function getLayerDisplayName(layer: Pick<LayerInfo, "kind" | "name">) {
  const name = layer.name?.trim();
  return name && name.length > 0 ? name : getLayerDefaultName(layer.kind);
}

export function clamp(value: number, min: number, max: number) {
  return Math.min(Math.max(value, min), max);
}

export function fullCanvasFrame(
  width = state.canvasWidth,
  height = state.canvasHeight,
): FrameRect {
  return { x: 0, y: 0, width, height };
}

/** Round to integer pixels and enforce a minimum 1px extent. Expansion beyond
 * the source image is allowed, so the origin/extent are NOT clamped to the
 * canvas. */
export function normalizeFrameRect(rect: FrameRect): FrameRect {
  return {
    x: Math.round(rect.x),
    y: Math.round(rect.y),
    width: Math.max(1, Math.round(rect.width)),
    height: Math.max(1, Math.round(rect.height)),
  };
}

export function framesMatch(a: FrameRect, b: FrameRect) {
  return a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
}

/** The committed output frame of the selected artboard (full image if none). */
export function getSelectedFrame(): FrameRect {
  const artboard = getSelectedArtboard();
  return artboard?.frame ?? fullCanvasFrame();
}

/** The frame currently being edited (draft), or the committed frame. */
export function getDraftFrame(): FrameRect {
  return state.frameDraft ?? getSelectedFrame();
}

export function hasActiveFrame() {
  return !framesMatch(getSelectedFrame(), fullCanvasFrame());
}

export function setSelectedArtboardFrame(frame: FrameRect) {
  const artboard = getSelectedArtboard();
  if (!artboard) return;
  setState("artboards", (candidate) => candidate.id === artboard.id, "frame", frame);
}

export function setSelectedArtboardBackground(color: ArtboardBackgroundColor | null) {
  const artboard = getSelectedArtboard();
  if (!artboard) return;
  setState(
    "artboards",
    (candidate) => candidate.id === artboard.id,
    "backgroundColor",
    color,
  );
}

/** Index of layer `id` in the current stack; throws if it is gone. */
export function getLayerIdx(id: LayerId) {
  const idx = state.layers.findIndex((layer) => layer.id === id);
  if (idx < 0) {
    throw new Error(`layer ${id} is not in the stack`);
  }
  return idx;
}

/** Index of the (single) image layer, or -1 if none. */
export function getEditorImageLayerIdx() {
  return state.layers.findIndex((layer) => layer.kind === "image");
}

/** Whether the currently selected layer is the image layer. The artboard frame
 * controls (viewport handles + inspector panel) and the image transform controls
 * are only shown in this case. */
export function isImageLayerSelected() {
  return state.layers[state.selectedLayerIdx]?.kind === "image";
}

export function showEditorView() {
  if (state.selectedArtboardId === null && !state.isLoading) {
    throw new Error("cannot show editor without a loaded image");
  }
  setState("currentView", "editor");
}

export function showMediaView() {
  setState("currentView", "media");
}

/** Begin a frame-resize drag: seed the draft from the committed frame. */
function startFrameDraft() {
  setState("frameDraft", getSelectedFrame());
}

/** Update the in-progress frame draft (during a resize drag). */
function updateFrameDraft(next: FrameRect) {
  setState("frameDraft", normalizeFrameRect(next));
}

function cancelFrameDraft() {
  setState("frameDraft", null);
}

export function useFrame() {
  return {
    startDraft: startFrameDraft,
    updateDraft: updateFrameDraft,
    cancelDraft: cancelFrameDraft,
  };
}
