import {
  type Component,
  createEffect,
  createMemo,
  createReaction,
  createSignal,
  onCleanup,
  Show,
} from "solid-js";
import { render } from "solid-js/web";
import { makeBrushCursor } from "../../viewport/brush-cursor";
import { compositeArtboard } from "../../viewport/compositor";
import {
  type Anchor,
  type AnchorLayer,
  type AnchorTarget,
  createAnchorLayer,
} from "../../viewport/overlay-anchor";
import {
  computeSnapGuides,
  drawSnapGuides,
  type SnapGuide,
  type SnapTarget,
  snapRectToGuides,
  type WorldRect,
} from "../../viewport/snap-guides";
import {
  buildTransform,
  screenToWorld,
  type WorldTransform,
  worldToScreen,
} from "../../viewport/transform";
import type { ImageTransformValues, MaskParamsInfo, TextTransformValues } from "../types";
import { type SampledColor, whiteBalanceCorrectionFromColor } from "../utils/color";
import {
  dragFrameHandle,
  type FrameResizeHandle,
  resolveCropAspectRatio,
} from "../utils/crop-aspect";
import {
  type ArtboardState,
  clamp,
  cropAspectRatioPreset,
  type FrameRect,
  getDraftFrame,
  getSelectedArtboard,
  getSelectedFrame,
  moveArtboardBy,
  setState,
  setWhiteBalancePickerLayerId,
  state,
  useFrame,
  whiteBalancePickerLayerId,
} from "../utils/editor-store";
import { useBrushOverlay } from "../utils/use-brush-overlay";
import { useFontList } from "../utils/use-font-list";
import { useLayerStack } from "../utils/use-layer-stack";
import { useArtboardRating, useOpenImage } from "../utils/use-open-image";
import { useToneSmoothing } from "../utils/use-tone-smoothing";
import { Button } from "./Button";
import { colorEditParams, DEFAULT_COLOR } from "./inspector/inspector-constants";
import { MediaRating } from "./MediaRating";
import { Slider } from "./Slider";
import { TextQuickControls } from "./TextQuickControls";

type MaskHandle = "start" | "end" | "center" | "edge";
type ImageResizeHandle = "top-left" | "top-right" | "bottom-right" | "bottom-left";
type ViewportTool = "select" | "text" | "mask_brush" | "gradient_mask";

type Gesture =
  | {
      kind: "pan";
      x: number;
      y: number;
      startX: number;
      startY: number;
      moved: boolean;
      tapArtboardId: string | null;
    }
  | { kind: "pinch"; dist: number; midX: number; midY: number }
  | {
      kind: "frame_resize";
      pointerId: number;
      handle: FrameResizeHandle;
      startX: number;
      startY: number;
      startFrame: FrameRect;
    }
  | {
      kind: "image_move";
      pointerId: number;
      layerIdx: number;
      startX: number;
      startY: number;
      origin: ImageTransformValues;
    }
  | {
      kind: "image_resize";
      pointerId: number;
      layerIdx: number;
      handle: ImageResizeHandle;
      origin: ImageTransformValues;
    }
  | {
      kind: "image_rotate";
      pointerId: number;
      layerIdx: number;
      centerX: number;
      centerY: number;
      startAngle: number;
      origin: ImageTransformValues;
    }
  | {
      kind: "mask";
      pointerId: number;
      handle: MaskHandle;
      startX: number;
      startY: number;
      params: MaskParamsInfo;
    }
  | {
      kind: "artboard";
      pointerId: number;
      artboardId: string;
      draggable: boolean;
      moved: boolean;
      startX: number;
      startY: number;
      x: number;
      y: number;
    }
  | {
      kind: "brush_paint";
      pointerId: number;
      lastImgX: number;
      lastImgY: number;
      erase: boolean;
    }
  | {
      kind: "text_move";
      pointerId: number;
      layerIdx: number;
      startImgX: number;
      startImgY: number;
      originTx: number;
      originTy: number;
    }
  | {
      kind: "text_rotate";
      pointerId: number;
      layerIdx: number;
      centerX: number;
      centerY: number;
      startAngle: number;
      origin: TextTransformValues;
    };

export function getViewWorldOffset(): { x: number; y: number } {
  const artboard = getSelectedArtboard();
  return artboard ? { x: artboard.worldX, y: artboard.worldY } : { x: 0, y: 0 };
}

export function toWorldX(localX: number): number {
  return localX + getViewWorldOffset().x;
}

export function toWorldY(localY: number): number {
  return localY + getViewWorldOffset().y;
}

export function getViewTransform(cssWidth: number, cssHeight: number): WorldTransform {
  const offset = getViewWorldOffset();
  const fit = useOpenImage().getViewportFitRef();
  return buildTransform(
    {
      centerX: state.viewportCenterX + offset.x,
      centerY: state.viewportCenterY + offset.y,
      zoom: state.viewportZoom,
    },
    { width: cssWidth, height: cssHeight },
    {
      x: fit.x + offset.x,
      y: fit.y + offset.y,
      width: fit.width,
      height: fit.height,
    },
  );
}

const HANDLE_SIZE = 10;
const ARTBOARD_BAR_HEIGHT = 28;
const ARTBOARD_CHROME_FADE = 0;
const ARTBOARD_DRAG_THRESHOLD = 6;
const CROP_ROTATION_SNAP_STEP = Math.PI / 36;
const SNAP_GUIDE_THRESHOLD_PX = 8;
// Window-style titlebar flush with the artboard's top edge: title | rating | close.
const ARTBOARD_BAR_CLASS =
  "box-border grid grid-cols-[1fr_auto_1fr] items-center gap-4xs rounded-t-md border border-b-0 border-white/10 bg-white/[0.04] pl-3xs type-control-xs text-white/40 transition-colors hover:bg-white/[0.07] hover:text-white/60 data-[selected=true]:bg-white/[0.09] data-[selected=true]:text-white/70";
const ARTBOARD_CLOSE_CLASS =
  "flex h-full w-7 items-center justify-self-end justify-center rounded-tr-md text-white/40 hover:bg-white/10 hover:text-white focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active)";

/** Linear → sRGB for CSS display. Mirrors the text inspector color conversion. */
function linearToSrgb(c: number): number {
  return c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1.0 / 2.4) - 0.055;
}

function textColorToCss(color: [number, number, number, number], opacity: number) {
  const r = Math.round(Math.max(0, Math.min(1, linearToSrgb(color[0]))) * 255);
  const g = Math.round(Math.max(0, Math.min(1, linearToSrgb(color[1]))) * 255);
  const b = Math.round(Math.max(0, Math.min(1, linearToSrgb(color[2]))) * 255);
  const a = Math.max(0, Math.min(1, color[3] * opacity));
  return `rgba(${r}, ${g}, ${b}, ${a})`;
}

function isMissingArtboardError(error: unknown) {
  return error instanceof Error && error.message === "artboard not found";
}

export const Viewport: Component = () => {
  const image = useOpenImage();
  let canvasRef: HTMLCanvasElement | undefined;
  let stageRef: HTMLDivElement | undefined;
  const [containerRef, setContainerRef] = createSignal<HTMLDivElement | null>(null);
  const layers = useLayerStack();
  const { fonts, refetch: refetchFonts } = useFontList();
  const [viewportTool, setViewportTool] = createSignal<ViewportTool>("select");
  const [draftMask, setDraftMask] = createSignal<MaskParamsInfo | null>(null);
  const [brushSize, setBrushSize] = createSignal(100);
  const [brushSoftness, setBrushSoftness] = createSignal(0.5);
  const brushOverlay = useBrushOverlay(() => brushPaintingActive());
  const [loadingArtboardImage, setLoadingArtboardImage] =
    createSignal<HTMLImageElement | null>(null);
  const rating = useArtboardRating(() => getSelectedArtboard());
  const activePointers = new Map<number, { x: number; y: number }>();
  let lastStagePointer: { x: number; y: number } | null = null;
  const setToneTarget = useToneSmoothing();
  let gesture: Gesture | null = null;
  let pendingBrushStampPromises: Promise<void>[] = [];

  // Floating, in-viewport controls for the selected text layer (size + weight),
  // anchored to the text's bounding box via the viewport/overlay-anchor
  // primitive. Created once the stage container exists; positioned every frame
  // in `syncTextControls`.
  let textControlsLayer: AnchorLayer | null = null;
  let textControlsAnchor: Anchor | null = null;
  let disposeTextControls: (() => void) | null = null;
  let artboardChromeLayer: AnchorLayer | null = null;
  // Rendered once and moved into the selected artboard's titlebar.
  let artboardRatingElement: HTMLElement | null = null;
  let disposeArtboardRating: (() => void) | null = null;
  // Single-artboard focus hides the titlebar; the rating then floats instead.
  const [ratingInArtboardBar, setRatingInArtboardBar] = createSignal(false);
  const artboardChromeAnchors = new Map<
    string,
    {
      bar: Anchor;
      barElement: HTMLElement;
      titleElement: HTMLElement;
      ratingSlot: HTMLElement;
      cleanup: () => void;
    }
  >();

  // Live drag offset for a text layer (image-pixel deltas). The rasterized
  // glyphs stay where they are until commit on pointer-up; the selection
  // rectangle alone tracks the pointer for smooth feedback without per-frame
  // Rust roundtrips.
  const [draftTextOffset, setDraftTextOffset] = createSignal<{
    layerIdx: number;
    dx: number;
    dy: number;
  } | null>(null);
  const [draftTextTransform, setDraftTextTransform] = createSignal<{
    layerIdx: number;
    transform: TextTransformValues;
  } | null>(null);
  const [editingTextLayerIdx, setEditingTextLayerIdx] = createSignal<number | null>(null);
  const [draftTextContent, setDraftTextContent] = createSignal<{
    layerIdx: number;
    content: string;
  } | null>(null);
  let textEditorRef: HTMLTextAreaElement | undefined;

  const TEXT_HANDLE_PADDING = 4;

  // Live drag transform for the selected image layer. While dragging the image's
  // move/rotate handles, the committed transform stays put (the renderer drives
  // off the committed value); this draft only feeds the handle UI until commit.
  const [draftImageTransform, setDraftImageTransform] = createSignal<{
    layerIdx: number;
    transform: ImageTransformValues;
  } | null>(null);
  let activeSnapGuides: SnapGuide[] = [];

  const selectedImageLayerIdx = (): number => {
    const idx = state.selectedLayerIdx;
    return state.layers[idx]?.kind === "image" ? idx : -1;
  };

  const imageLayerTransform = (layerIdx: number): ImageTransformValues => {
    const draft = draftImageTransform();
    if (draft && draft.layerIdx === layerIdx) return draft.transform;
    const tr = state.layers[layerIdx]?.transform;
    return {
      tx: tr?.tx ?? 0,
      ty: tr?.ty ?? 0,
      scale_x: tr?.scale_x ?? 1,
      scale_y: tr?.scale_y ?? 1,
      rotation: tr?.rotation ?? 0,
    };
  };

  function selectedViewportCamera() {
    const offset = getViewWorldOffset();
    return {
      centerX: state.viewportCenterX + offset.x,
      centerY: state.viewportCenterY + offset.y,
      zoom: state.viewportZoom,
    };
  }

  function selectedViewportFit() {
    const offset = getViewWorldOffset();
    const fit = image.getViewportFitRef();
    return {
      x: fit.x + offset.x,
      y: fit.y + offset.y,
      width: fit.width,
      height: fit.height,
    };
  }

  function rectToWorld(rect: WorldRect): WorldRect {
    const offset = getViewWorldOffset();
    return {
      x: rect.x + offset.x,
      y: rect.y + offset.y,
      width: rect.width,
      height: rect.height,
    };
  }

  function boundsFromPoints(points: readonly { x: number; y: number }[]): WorldRect {
    const minX = Math.min(...points.map((point) => point.x));
    const maxX = Math.max(...points.map((point) => point.x));
    const minY = Math.min(...points.map((point) => point.y));
    const maxY = Math.max(...points.map((point) => point.y));
    return { x: minX, y: minY, width: maxX - minX, height: maxY - minY };
  }

  function transformedRectBounds(
    rect: WorldRect,
    center: { x: number; y: number },
    transform: Pick<ImageTransformValues, "scale_x" | "scale_y" | "rotation">,
  ): WorldRect {
    const cos = Math.cos(transform.rotation);
    const sin = Math.sin(transform.rotation);
    const scaleX = transform.scale_x || 1;
    const scaleY = transform.scale_y || 1;
    const transformPoint = (x: number, y: number) => {
      const ux = (x - center.x) * scaleX;
      const uy = (y - center.y) * scaleY;
      return {
        x: center.x + ux * cos - uy * sin,
        y: center.y + ux * sin + uy * cos,
      };
    };
    return boundsFromPoints([
      transformPoint(rect.x, rect.y),
      transformPoint(rect.x + rect.width, rect.y),
      transformPoint(rect.x + rect.width, rect.y + rect.height),
      transformPoint(rect.x, rect.y + rect.height),
    ]);
  }

  function imageLayerCanvasBounds(
    layerIdx: number,
    transform: ImageTransformValues = imageLayerTransform(layerIdx),
  ): WorldRect | null {
    const artboard = getSelectedArtboard();
    if (!artboard) return null;
    const cx = artboard.width * 0.5;
    const cy = artboard.height * 0.5;
    const cos = Math.cos(transform.rotation);
    const sin = Math.sin(transform.rotation);
    const transformPoint = (x: number, y: number) => {
      const ux = (x - cx) * (transform.scale_x || 1);
      const uy = (y - cy) * (transform.scale_y || 1);
      return {
        x: cx + ux * cos - uy * sin + transform.tx,
        y: cy + ux * sin + uy * cos + transform.ty,
      };
    };
    return boundsFromPoints([
      transformPoint(0, 0),
      transformPoint(artboard.width, 0),
      transformPoint(artboard.width, artboard.height),
      transformPoint(0, artboard.height),
    ]);
  }

  // Live image-transform preview during a drag. setImageTransform re-renders via
  // the backend, so we coalesce to a single in-flight call plus the latest
  // pending transform (mirroring the preview coalescing elsewhere) to keep the
  // content tracking the handles without flooding the renderer.
  let imageTransformPreviewPending: {
    layerIdx: number;
    transform: ImageTransformValues;
  } | null = null;
  let imageTransformPreviewFlushPromise: Promise<void> | null = null;
  async function flushImageTransformPreview() {
    if (imageTransformPreviewFlushPromise) return imageTransformPreviewFlushPromise;
    imageTransformPreviewFlushPromise = (async () => {
      try {
        while (imageTransformPreviewPending) {
          const pending = imageTransformPreviewPending;
          imageTransformPreviewPending = null;
          await layers.setImageTransform(state.layers[pending.layerIdx].id, pending.transform);
        }
      } finally {
        imageTransformPreviewFlushPromise = null;
      }
    })();
    return imageTransformPreviewFlushPromise;
  }
  function scheduleImageTransformPreview(
    layerIdx: number,
    transform: ImageTransformValues,
  ) {
    imageTransformPreviewPending = { layerIdx, transform };
    void flushImageTransformPreview();
  }

  async function finishImageTransformPreview() {
    await flushImageTransformPreview();
  }

  const selectedMaskParams = (): MaskParamsInfo | null => {
    if (state.selectedLayerPart !== "mask") return null;
    const layer = state.layers[state.selectedLayerIdx];
    if (!layer?.has_mask || !layer.mask_params) return null;
    return layer.mask_params;
  };

  const shouldShowZoomIndicator = () =>
    state.viewportZoom > 1.001 || state.viewportZoom < 0.999;
  const viewportZoomPercent = () => image.getViewportZoomPercent();
  const zoomIndicatorPositionClass = () => "right-4 top-4";

  const activeMask = (): MaskParamsInfo | null => draftMask() ?? selectedMaskParams();

  // Brush painting is live when a brush mask is selected, or when the mask
  // brush tool is armed with no mask selected — in that case the brush mask is
  // created lazily on the first stroke (see ensureBrushMaskForPainting).
  const brushPaintingActive = (): boolean => {
    const kind = activeMask()?.kind;
    if (kind === "brush") return true;
    return viewportTool() === "mask_brush" && kind === undefined;
  };
  const selectedArtboard = () => getSelectedArtboard();

  const brushCursorStyle = createMemo((): string | undefined => {
    if (!brushPaintingActive()) return undefined;
    const sw = state.viewportScreenWidth;
    const sh = state.viewportScreenHeight;
    const cw = state.canvasWidth;
    const ch = state.canvasHeight;
    if (sw <= 0 || sh <= 0 || cw <= 0 || ch <= 0) return "none";
    const fitScale = Math.min(sw / cw, sh / ch) * state.viewportZoom;
    return makeBrushCursor(brushSize(), fitScale);
  });
  const viewportCursorStyle = createMemo(() => {
    if (whiteBalancePickerLayerId() !== null) return "crosshair";
    const brushCursor = brushCursorStyle();
    if (brushCursor) return brushCursor;
    return viewportTool() === "text" ? "text" : undefined;
  });

  const isMaskTool = (tool: ViewportTool) =>
    tool === "mask_brush" || tool === "gradient_mask";

  function selectViewportTool(tool: ViewportTool) {
    if (
      !isMaskTool(tool) &&
      isMaskTool(viewportTool()) &&
      state.selectedLayerPart === "mask"
    ) {
      layers.select(state.selectedLayerId);
    }
    setViewportTool(tool);
  }

  function activateMaskBrushTool() {
    const idx = state.selectedLayerIdx;
    const layer = state.layers[idx];
    if (!layer) return;
    // Painting only needs the parent layer selected; drop any mask-part
    // selection (e.g. gradient-mask editing) instead of carrying it over. The
    // brush mask itself is only created once the user actually draws a stroke.
    if (state.selectedLayerPart === "mask") {
      layers.select(layer.id);
    }
    setViewportTool("mask_brush");
  }

  async function activateGradientMaskTool() {
    const idx = state.selectedLayerIdx;
    const layer = state.layers[idx];
    if (!layer) return;
    try {
      const kind = layer.mask_params?.kind;
      if (layer.has_mask && (kind === "linear" || kind === "radial")) {
        layers.selectMask(layer.id);
      } else {
        await layers.applyGradientMask({
          kind: "linear",
          layer: layer.id,
          x1: 0,
          y1: 0,
          x2: 0,
          y2: state.canvasHeight,
        });
      }
      setViewportTool("gradient_mask");
    } catch (error) {
      handleViewportArtboardActionError(error);
    }
  }

  // Switch the active gradient mask between linear and radial, carrying the
  // existing geometry over so the mask stays roughly in place.
  async function setGradientMaskKind(kind: "linear" | "radial") {
    const mp = activeMask();
    const layer = state.layers[state.selectedLayerIdx];
    if (!mp || mp.kind === kind || mp.kind === "brush") return;
    try {
      if (kind === "radial") {
        const x1 = mp.x1 ?? 0;
        const y1 = mp.y1 ?? 0;
        const x2 = mp.x2 ?? 0;
        const y2 = mp.y2 ?? state.canvasHeight;
        await layers.applyGradientMask({
          kind: "radial",
          layer: layer.id,
          cx: (x1 + x2) / 2,
          cy: (y1 + y2) / 2,
          radius: Math.max(1, Math.hypot(x2 - x1, y2 - y1) / 2),
        });
      } else {
        const cx = mp.cx ?? state.canvasWidth / 2;
        const cy = mp.cy ?? state.canvasHeight / 2;
        const radius =
          mp.radius ?? Math.min(state.canvasWidth, state.canvasHeight) / 2;
        await layers.applyGradientMask({
          kind: "linear",
          layer: layer.id,
          x1: cx,
          y1: cy - radius,
          x2: cx,
          y2: cy + radius,
        });
      }
    } catch (error) {
      handleViewportArtboardActionError(error);
    }
  }

  // The mask tools operate on the selected layer's mask; once a mask of a kind
  // the tool doesn't handle becomes active (e.g. selected via the layer list),
  // fall back to the select tool so the pressed state matches what clicks do.
  createEffect(() => {
    const tool = viewportTool();
    const kind = activeMask()?.kind;
    if (tool === "mask_brush" && (kind === "linear" || kind === "radial")) {
      setViewportTool("select");
    } else if (tool === "gradient_mask" && kind !== "linear" && kind !== "radial") {
      setViewportTool("select");
    }
  });

  const maskKindButtonClass = (kind: "linear" | "radial") =>
    `rounded-full px-3xs py-5xs transition ${
      activeMask()?.kind === kind
        ? "bg-white/20 text-white"
        : "text-white/35 hover:bg-white/10 hover:text-white"
    }`;

  const viewportToolButtonClass = (tool: ViewportTool) =>
    `flex h-9 w-9 items-center justify-center rounded-md border text-white transition ${
      viewportTool() === tool
        ? "border-sky-300/60 bg-white/20"
        : "border-transparent bg-transparent text-white/65 hover:border-white/15 hover:bg-white/10 hover:text-white"
    }`;

  const previewDebugMap = createMemo(() => {
    if (!import.meta.env.DEV) return null;
    const canvasWidth = state.canvasWidth;
    const canvasHeight = state.canvasHeight;
    const viewportWidth = state.viewportScreenWidth;
    const viewportHeight = state.viewportScreenHeight;
    if (
      canvasWidth <= 0 ||
      canvasHeight <= 0 ||
      viewportWidth <= 0 ||
      viewportHeight <= 0
    ) {
      return null;
    }

    const fit = image.getViewportFitRef();
    if (fit.width <= 0 || fit.height <= 0) return null;
    const fitScale = Math.min(viewportWidth / fit.width, viewportHeight / fit.height);
    const imageScale = fitScale * state.viewportZoom;
    if (imageScale <= 0) return null;

    const imageX = viewportWidth * 0.5 - (state.viewportCenterX - fit.x) * imageScale;
    const imageY = viewportHeight * 0.5 - (state.viewportCenterY - fit.y) * imageScale;
    const screenLeft = Math.max(0, imageX);
    const screenTop = Math.max(0, imageY);
    const screenRight = Math.min(viewportWidth, imageX + fit.width * imageScale);
    const screenBottom = Math.min(viewportHeight, imageY + fit.height * imageScale);
    const visible =
      screenRight > screenLeft && screenBottom > screenTop
        ? {
            x: fit.x + (screenLeft - imageX) / imageScale,
            y: fit.y + (screenTop - imageY) / imageScale,
            width: (screenRight - screenLeft) / imageScale,
            height: (screenBottom - screenTop) / imageScale,
          }
        : null;

    const mapWidth = 180;
    const mapHeight = 120;
    const scale = Math.min(mapWidth / canvasWidth, mapHeight / canvasHeight);
    const contentWidth = canvasWidth * scale;
    const contentHeight = canvasHeight * scale;
    const offsetX = (mapWidth - contentWidth) * 0.5;
    const offsetY = (mapHeight - contentHeight) * 0.5;
    const rect = (
      source: { x: number; y: number; width: number; height: number } | null,
    ) =>
      source
        ? {
            x: offsetX + source.x * scale,
            y: offsetY + source.y * scale,
            width: source.width * scale,
            height: source.height * scale,
          }
        : null;

    const previewTile = image.previewTile();
    const backdropTile = image.backdropTile();
    return {
      mapWidth,
      mapHeight,
      canvas: { x: offsetX, y: offsetY, width: contentWidth, height: contentHeight },
      visible: rect(visible),
      preview: rect(previewTile),
      backdrop: rect(backdropTile),
      visibleLabel: visible
        ? `${Math.round(visible.width)}x${Math.round(visible.height)} @ ${Math.round(
            visible.x,
          )},${Math.round(visible.y)}`
        : "none",
      previewLabel: previewTile
        ? `${previewTile.image.width}x${previewTile.image.height} / ${Math.round(
            previewTile.width,
          )}x${Math.round(previewTile.height)}`
        : "none",
      backdropLabel: backdropTile
        ? `${backdropTile.image.width}x${backdropTile.image.height}`
        : "none",
    };
  });

  function handleViewportArtboardActionError(error: unknown) {
    if (isMissingArtboardError(error)) {
      return;
    }
    setState("loadError", error instanceof Error ? error.message : String(error));
  }

  // Pending lazy brush-mask creation; stamps issued while it is in flight are
  // chained behind it so they never reach a layer without a brush mask.
  let brushMaskCreate: Promise<void> | null = null;

  function ensureBrushMaskForPainting(layerIdx: number) {
    if (brushMaskCreate) return;
    const layer = state.layers[layerIdx];
    if (!layer || (layer.has_mask && layer.mask_params?.kind === "brush")) {
      return;
    }
    brushMaskCreate = layers.createBrushMask(layer.id).finally(() => {
      brushMaskCreate = null;
    });
    brushMaskCreate.catch(handleViewportArtboardActionError);
  }

  function stampBrushMaskAt(
    layerIdx: number,
    imgX: number,
    imgY: number,
    erase: boolean,
  ) {
    const stamp = () =>
      layers.stampBrushMask(
        state.layers[layerIdx].id,
        imgX,
        imgY,
        brushSize(),
        brushSoftness(),
        erase,
      );
    const promise = brushMaskCreate ? brushMaskCreate.then(stamp) : stamp();
    pendingBrushStampPromises.push(promise);
    promise.catch(handleViewportArtboardActionError);
  }

  async function finishBrushStroke() {
    const pending = pendingBrushStampPromises;
    pendingBrushStampPromises = [];
    await Promise.allSettled(pending);
    await layers.endBrushStroke();
    await image.refreshPreview();
  }

  function requestArtboardSelection(artboardId: string) {
    void image.selectArtboard(artboardId).catch(handleViewportArtboardActionError);
  }

  function requestArtboardClose(artboardId: string) {
    void image.closeArtboard(artboardId).catch(handleViewportArtboardActionError);
  }

  function beginArtboardTitleGesture(event: PointerEvent, artboardId: string) {
    if (!stageRef || event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    if (editingTextLayerIdx() !== null) {
      void finishTextEditing().catch(handleViewportArtboardActionError);
    }
    activeSnapGuides = [];
    lastStagePointer = { x: event.clientX, y: event.clientY };
    activePointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    gesture = {
      kind: "artboard",
      pointerId: event.pointerId,
      artboardId,
      draggable: true,
      moved: false,
      startX: event.clientX,
      startY: event.clientY,
      x: event.clientX,
      y: event.clientY,
    };
    stageRef.setPointerCapture(event.pointerId);
    requestDraw();
  }

  function ensureArtboardChromeAnchors(artboard: ArtboardState) {
    const existing = artboardChromeAnchors.get(artboard.id);
    if (existing) return existing;
    if (!artboardChromeLayer) {
      throw new Error("artboard chrome layer is required before creating anchors");
    }

    const bar = artboardChromeLayer.add(
      {
        artboard,
        x: artboard.frame.x,
        y: artboard.frame.y,
        width: artboard.frame.width,
        height: artboard.frame.height,
      },
      { anchor: { x: 0, y: 0 }, origin: { x: 0, y: 1 }, hideWhenOffscreen: false },
    );
    const barElement = document.createElement("div");
    barElement.className = ARTBOARD_BAR_CLASS;
    barElement.style.height = `${ARTBOARD_BAR_HEIGHT}px`;
    barElement.style.cursor = "grab";
    const titleElement = document.createElement("span");
    titleElement.className = "min-w-0 truncate";
    const ratingSlot = document.createElement("div");
    ratingSlot.className = "flex justify-center";
    const closeButton = document.createElement("button");
    closeButton.type = "button";
    closeButton.className = ARTBOARD_CLOSE_CLASS;
    closeButton.title = "Close artboard";
    closeButton.setAttribute("aria-label", "Close artboard");
    closeButton.innerHTML =
      '<svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg>';
    barElement.append(titleElement, ratingSlot, closeButton);
    bar.element.appendChild(barElement);

    const barPointerDown = (event: PointerEvent) =>
      beginArtboardTitleGesture(event, artboard.id);
    const closeStop = (event: Event) => {
      event.preventDefault();
      event.stopPropagation();
    };
    const closeClick = (event: MouseEvent) => {
      event.preventDefault();
      event.stopPropagation();
      requestArtboardClose(artboard.id);
    };
    barElement.addEventListener("pointerdown", barPointerDown);
    ratingSlot.addEventListener("pointerdown", closeStop);
    closeButton.addEventListener("pointerdown", closeStop);
    closeButton.addEventListener("pointerup", closeStop);
    closeButton.addEventListener("click", closeClick);

    const entry = {
      bar,
      barElement,
      titleElement,
      ratingSlot,
      cleanup() {
        barElement.removeEventListener("pointerdown", barPointerDown);
        ratingSlot.removeEventListener("pointerdown", closeStop);
        closeButton.removeEventListener("pointerdown", closeStop);
        closeButton.removeEventListener("pointerup", closeStop);
        closeButton.removeEventListener("click", closeClick);
        bar.remove();
      },
    };
    artboardChromeAnchors.set(artboard.id, entry);
    return entry;
  }

  function syncArtboardChrome(
    transform: WorldTransform,
    visibleArtboardIds: readonly string[],
  ) {
    const layer = artboardChromeLayer;
    if (!layer) return;
    const ratingElement = artboardRatingElement;
    if (!ratingElement) {
      throw new Error("artboard rating element is created with the chrome layer");
    }
    const artboardIds = new Set(state.artboards.map((artboard) => artboard.id));
    for (const [artboardId, entry] of artboardChromeAnchors) {
      if (!artboardIds.has(artboardId)) {
        entry.cleanup();
        artboardChromeAnchors.delete(artboardId);
      }
    }

    let ratingInBar = false;
    for (const artboard of state.artboards) {
      const entry = ensureArtboardChromeAnchors(artboard);
      const isSelected = artboard.id === state.selectedArtboardId;
      const shouldFadeChrome =
        visibleArtboardIds.length === 1 && visibleArtboardIds[0] === artboard.id;
      const frame = isSelected ? getDraftFrame() : artboard.frame;
      entry.bar.setTarget({
        artboard,
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
      });
      entry.barElement.style.width = `${frame.width * transform.scale}px`;
      entry.barElement.dataset.selected = String(isSelected);
      entry.bar.element.style.opacity = shouldFadeChrome
        ? String(ARTBOARD_CHROME_FADE)
        : "1";
      entry.titleElement.textContent = artboard.title;
      entry.barElement.title = artboard.title;
      if (isSelected && rating.ratingId() !== null && !shouldFadeChrome) {
        if (ratingElement.parentElement !== entry.ratingSlot) {
          entry.ratingSlot.appendChild(ratingElement);
        }
        ratingInBar = true;
      }
    }
    if (!ratingInBar) ratingElement.remove();
    setRatingInArtboardBar(ratingInBar);
    layer.sync(transform);
  }

  // Build the camera for the current viewport state
  function sampleTileColor(
    tile: {
      image: ImageData;
      x: number;
      y: number;
      width: number;
      height: number;
    } | null,
    x: number,
    y: number,
  ): SampledColor | null {
    if (!tile) {
      return null;
    }
    if (
      x < tile.x ||
      y < tile.y ||
      x >= tile.x + tile.width ||
      y >= tile.y + tile.height
    ) {
      return null;
    }
    const imageX = clamp(
      Math.floor(((x - tile.x) / tile.width) * tile.image.width),
      0,
      tile.image.width - 1,
    );
    const imageY = clamp(
      Math.floor(((y - tile.y) / tile.height) * tile.image.height),
      0,
      tile.image.height - 1,
    );
    const pixelData = tile.image.data as ArrayLike<number>;
    let red = 0;
    let green = 0;
    let blue = 0;
    let alpha = 0;
    let count = 0;
    for (let offsetY = -1; offsetY <= 1; offsetY += 1) {
      const sampleY = clamp(imageY + offsetY, 0, tile.image.height - 1);
      for (let offsetX = -1; offsetX <= 1; offsetX += 1) {
        const sampleX = clamp(imageX + offsetX, 0, tile.image.width - 1);
        const index = (sampleY * tile.image.width + sampleX) * 4;
        red += pixelData[index];
        green += pixelData[index + 1];
        blue += pixelData[index + 2];
        alpha += pixelData[index + 3];
        count += 1;
      }
    }
    if (count <= 0) {
      throw new Error("tile color sampling requires at least one sample");
    }
    const normalize = tile.image.data instanceof Uint8ClampedArray ? 255 : 1;
    const averageAlpha = alpha / count / normalize;
    if (averageAlpha <= 0) {
      return null;
    }
    const averageRed = red / count / normalize;
    const averageGreen = green / count / normalize;
    const averageBlue = blue / count / normalize;
    return {
      red: averageRed,
      green: averageGreen,
      blue: averageBlue,
      alpha: averageAlpha,
      colorSpace:
        (tile.image as { colorSpace?: PredefinedColorSpace }).colorSpace ?? "srgb",
    };
  }

  function sampleViewportColorFromPointer(clientX: number, clientY: number) {
    if (!stageRef) {
      return null;
    }
    const artboard = getSelectedArtboard();
    if (!artboard) {
      return null;
    }
    const rect = stageRef.getBoundingClientRect();
    const cssX = clientX - rect.left;
    const cssY = clientY - rect.top;
    const transform = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (transform.scale <= 0) {
      return null;
    }
    const world = screenToWorld(cssX, cssY, transform);
    const localX = world.x - artboard.worldX;
    const localY = world.y - artboard.worldY;
    if (
      localX < 0 ||
      localY < 0 ||
      localX >= artboard.width ||
      localY >= artboard.height
    ) {
      return null;
    }
    const frame = getSelectedFrame();
    if (
      localX < frame.x ||
      localY < frame.y ||
      localX >= frame.x + frame.width ||
      localY >= frame.y + frame.height
    ) {
      return null;
    }
    const visiblePreview = image.previewTile() ?? artboard.previewTile;
    const visibleBackdrop = image.backdropTile() ?? artboard.backdropTile;
    return (
      sampleTileColor(visiblePreview, localX, localY) ??
      sampleTileColor(visibleBackdrop, localX, localY)
    );
  }

  function updateViewportToneFromPointer(clientX: number, clientY: number) {
    const color = sampleViewportColorFromPointer(clientX, clientY);
    if (!color) {
      setToneTarget(null);
      return;
    }
    const tone =
      (color.red * 0.2126 + color.green * 0.7152 + color.blue * 0.0722) * color.alpha;
    setToneTarget(tone);
  }

  function applyWhiteBalancePick(clientX: number, clientY: number) {
    const pickerLayer = whiteBalancePickerLayerId();
    if (pickerLayer === null) {
      return false;
    }
    const layer = state.layers.find((candidate) => candidate.id === pickerLayer);
    if (layer?.kind !== "adjustment") {
      setWhiteBalancePickerLayerId(null);
      return true;
    }
    const sample = sampleViewportColorFromPointer(clientX, clientY);
    if (!sample) {
      return true;
    }
    const current = { ...DEFAULT_COLOR, ...layer.adjustments?.color };
    const correction = whiteBalanceCorrectionFromColor(sample);
    void layers.applyEdit({
      layer: layer.id,
      ...colorEditParams(current),
      temperature: clamp(current.temperature + correction.temperature, -1, 1),
      tint: clamp(current.tint + correction.tint, -1, 1),
    });
    setWhiteBalancePickerLayerId(null);
    return true;
  }

  function maskHandleAtPoint(sx: number, sy: number): MaskHandle | null {
    if (!stageRef) return null;
    const mp = activeMask();
    // Brush masks don't have drag handles
    if (!mp || mp.kind === "brush") return null;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return null;

    const toScreen = (ax: number, ay: number) =>
      worldToScreen(toWorldX(ax), toWorldY(ay), t);
    const GRAB_R = 14;

    if (mp.kind === "linear") {
      const s = toScreen(mp.x1 ?? 0, mp.y1 ?? 0);
      const e = toScreen(mp.x2 ?? 0, mp.y2 ?? 0);
      if (Math.hypot(sx - s.x, sy - s.y) <= GRAB_R) return "start";
      if (Math.hypot(sx - e.x, sy - e.y) <= GRAB_R) return "end";
    } else {
      const c = toScreen(mp.cx ?? 0, mp.cy ?? 0);
      const edgeX = (mp.cx ?? 0) + (mp.radius ?? 0);
      const edgeY = mp.cy ?? 0;
      const e = toScreen(edgeX, edgeY);
      if (Math.hypot(sx - e.x, sy - e.y) <= GRAB_R) return "edge";
      if (Math.hypot(sx - c.x, sy - c.y) <= GRAB_R) return "center";
    }
    return null;
  }

  function drawMaskOverlay(
    ctx: CanvasRenderingContext2D,
    cssWidth: number,
    cssHeight: number,
  ) {
    // Brush painting can be live without the mask part being selected (mask
    // brush tool armed on the parent layer), so it doesn't require activeMask.
    const mp = activeMask();
    const brushLive = brushPaintingActive();
    if (!mp && !brushLive) return;
    const t = getViewTransform(cssWidth, cssHeight);
    if (t.scale <= 0) return;

    const toScreen = (ax: number, ay: number) =>
      worldToScreen(toWorldX(ax), toWorldY(ay), t);

    ctx.save();

    const drawHandle = (x: number, y: number, filled: boolean) => {
      ctx.beginPath();
      ctx.arc(x, y, 8.5, 0, Math.PI * 2);
      ctx.strokeStyle = "rgba(0, 0, 0, 0.6)";
      ctx.lineWidth = 3;
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(x, y, 7, 0, Math.PI * 2);
      if (filled) {
        ctx.fillStyle = "#ffffff";
        ctx.fill();
      } else {
        ctx.strokeStyle = "#ffffff";
        ctx.lineWidth = 2;
        ctx.stroke();
      }
    };

    if (brushLive || !mp) {
      const overlayCanvas = brushOverlay.canvas();
      if (overlayCanvas) {
        const tl = worldToScreen(toWorldX(0), toWorldY(0), t);
        const br = worldToScreen(
          toWorldX(state.canvasWidth),
          toWorldY(state.canvasHeight),
          t,
        );
        ctx.drawImage(overlayCanvas, tl.x, tl.y, br.x - tl.x, br.y - tl.y);
      }
      ctx.restore();
      return;
    }

    if (mp.kind === "linear") {
      const s = toScreen(mp.x1 ?? 0, mp.y1 ?? 0);
      const e = toScreen(mp.x2 ?? 0, mp.y2 ?? 0);

      ctx.setLineDash([6, 4]);
      ctx.lineWidth = 3;
      ctx.strokeStyle = "rgba(0, 0, 0, 0.4)";
      ctx.beginPath();
      ctx.moveTo(s.x, s.y);
      ctx.lineTo(e.x, e.y);
      ctx.stroke();
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = "rgba(255, 255, 255, 0.5)";
      ctx.beginPath();
      ctx.moveTo(s.x, s.y);
      ctx.lineTo(e.x, e.y);
      ctx.stroke();
      ctx.setLineDash([]);

      drawHandle(s.x, s.y, false);
      drawHandle(e.x, e.y, true);
    } else {
      const c = toScreen(mp.cx ?? 0, mp.cy ?? 0);
      const r = (mp.radius ?? 0) * t.scale;

      ctx.setLineDash([6, 4]);
      ctx.lineWidth = 3;
      ctx.strokeStyle = "rgba(0, 0, 0, 0.3)";
      ctx.beginPath();
      ctx.arc(c.x, c.y, r, 0, Math.PI * 2);
      ctx.stroke();
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = "rgba(255, 255, 255, 0.4)";
      ctx.beginPath();
      ctx.arc(c.x, c.y, r, 0, Math.PI * 2);
      ctx.stroke();
      ctx.setLineDash([]);

      drawHandle(c.x, c.y, true);

      const edgeX = (mp.cx ?? 0) + (mp.radius ?? 0);
      const edgeY = mp.cy ?? 0;
      const e = toScreen(edgeX, edgeY);
      drawHandle(e.x, e.y, false);
    }
    ctx.restore();
  }

  /** Screen-space corner/edge anchor points of the selected artboard's draft
   *  frame world-rect, keyed by handle name. */
  function frameHandlePoints(
    t: WorldTransform,
  ): Record<FrameResizeHandle, { x: number; y: number }> | null {
    const frame = getDraftFrame();
    const tl = worldToScreen(toWorldX(frame.x), toWorldY(frame.y), t);
    const br = worldToScreen(
      toWorldX(frame.x + frame.width),
      toWorldY(frame.y + frame.height),
      t,
    );
    const midX = (tl.x + br.x) * 0.5;
    const midY = (tl.y + br.y) * 0.5;
    return {
      "top-left": { x: tl.x, y: tl.y },
      top: { x: midX, y: tl.y },
      "top-right": { x: br.x, y: tl.y },
      right: { x: br.x, y: midY },
      "bottom-right": { x: br.x, y: br.y },
      bottom: { x: midX, y: br.y },
      "bottom-left": { x: tl.x, y: br.y },
      left: { x: tl.x, y: midY },
    };
  }

  /** Hit-test the selected artboard's frame world-rect. Corners/edges → the
   *  matching resize handle; interior → "move"; outside → null. */
  function frameHandleAtPoint(
    screenX: number,
    screenY: number,
  ): FrameResizeHandle | "move" | null {
    if (!stageRef) return null;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return null;
    const points = frameHandlePoints(t);
    if (!points) return null;
    const SLOP = 8;
    for (const handle of Object.keys(points) as FrameResizeHandle[]) {
      const p = points[handle];
      if (Math.abs(screenX - p.x) <= SLOP && Math.abs(screenY - p.y) <= SLOP) {
        return handle;
      }
    }
    const left = points["top-left"].x;
    const top = points["top-left"].y;
    const right = points["bottom-right"].x;
    const bottom = points["bottom-right"].y;
    if (screenX >= left && screenX <= right && screenY >= top && screenY <= bottom) {
      return "move";
    }
    return null;
  }

  /** Draw the selected artboard's frame outline + 8 resize handles. During a
   *  resize drag, also dim the region outside the draft frame (crop preview). */
  function drawFrameOverlay(
    ctx: CanvasRenderingContext2D,
    cssWidth: number,
    cssHeight: number,
  ) {
    // Frame resize handles are only shown when the image layer is selected.
    if (!getSelectedArtboard() || selectedImageLayerIdx() < 0) return;
    const t = getViewTransform(cssWidth, cssHeight);
    if (t.scale <= 0) return;
    const points = frameHandlePoints(t);
    if (!points) return;
    const left = points["top-left"].x;
    const top = points["top-left"].y;
    const right = points["bottom-right"].x;
    const bottom = points["bottom-right"].y;
    const width = right - left;
    const height = bottom - top;

    ctx.save();
    if (gesture?.kind === "frame_resize") {
      // Dim everything outside the draft frame to show what's cropped out.
      ctx.fillStyle = "rgba(0, 0, 0, 0.55)";
      ctx.beginPath();
      ctx.rect(0, 0, cssWidth, cssHeight);
      ctx.rect(left, top, width, height);
      ctx.fill("evenodd");
    }
    ctx.strokeStyle = "rgba(255, 255, 255, 0.95)";
    ctx.lineWidth = 1;
    ctx.strokeRect(left, top, width, height);
    ctx.fillStyle = "#ffffff";
    for (const handle of Object.keys(points) as FrameResizeHandle[]) {
      const p = points[handle];
      ctx.fillRect(p.x - 3, p.y - 3, 6, 6);
    }
    ctx.restore();
  }

  /** Screen-space geometry of the selected image layer's bounding box AFTER its
   *  (draft-aware) affine transform — four corners, center, and the bottom-edge
   *  midpoint + outward normal used to place the rotation handle. The forward
   *  transform mirrors the renderer: canvas = center + R(θ)·S·(p − center) + t. */
  function imageLayerScreenBox(layerIdx: number, t: WorldTransform) {
    const artboard = getSelectedArtboard();
    if (!artboard) return null;
    const w = artboard.width;
    const h = artboard.height;
    const tr = imageLayerTransform(layerIdx);
    const cx = w * 0.5;
    const cy = h * 0.5;
    const cos = Math.cos(tr.rotation);
    const sin = Math.sin(tr.rotation);
    const toScreen = (sx: number, sy: number) => {
      const ux = (sx - cx) * tr.scale_x;
      const uy = (sy - cy) * tr.scale_y;
      const canvasX = cx + ux * cos - uy * sin + tr.tx;
      const canvasY = cy + ux * sin + uy * cos + tr.ty;
      return worldToScreen(toWorldX(canvasX), toWorldY(canvasY), t);
    };
    const corners = [toScreen(0, 0), toScreen(w, 0), toScreen(w, h), toScreen(0, h)];
    const center = worldToScreen(toWorldX(cx + tr.tx), toWorldY(cy + tr.ty), t);
    const rotateAnchorX = (corners[2].x + corners[3].x) * 0.5;
    const rotateAnchorY = (corners[2].y + corners[3].y) * 0.5;
    // Outward normal of the bottom edge, pointing away from the center so the
    // rotation handle stays below the box regardless of rotation.
    let nx = -(corners[3].y - corners[2].y);
    let ny = corners[3].x - corners[2].x;
    const nlen = Math.hypot(nx, ny) || 1;
    nx /= nlen;
    ny /= nlen;
    if ((rotateAnchorX - center.x) * nx + (rotateAnchorY - center.y) * ny < 0) {
      nx = -nx;
      ny = -ny;
    }
    return {
      corners,
      centerX: center.x,
      centerY: center.y,
      rotateAnchorX,
      rotateAnchorY,
      rotateNormalX: nx,
      rotateNormalY: ny,
    };
  }

  /** Screen position of the rotation handle for the selected image layer. */
  function imageRotateHandlePoint(
    box: NonNullable<ReturnType<typeof imageLayerScreenBox>>,
  ) {
    return {
      x: box.rotateAnchorX + box.rotateNormalX * IMAGE_ROTATE_HANDLE_OFFSET,
      y: box.rotateAnchorY + box.rotateNormalY * IMAGE_ROTATE_HANDLE_OFFSET,
    };
  }

  const IMAGE_ROTATE_HANDLE_OFFSET = 30;
  const IMAGE_MIN_SCALE = 0.02;

  const IMAGE_RESIZE_HANDLES: readonly ImageResizeHandle[] = [
    "top-left",
    "top-right",
    "bottom-right",
    "bottom-left",
  ];

  const IMAGE_RESIZE_HANDLE_INDEX: Record<ImageResizeHandle, number> = {
    "top-left": 0,
    "top-right": 1,
    "bottom-right": 2,
    "bottom-left": 3,
  };

  function screenToCanvasPoint(screenX: number, screenY: number, t: WorldTransform) {
    const world = screenToWorld(screenX, screenY, t);
    const offset = getViewWorldOffset();
    return { x: world.x - offset.x, y: world.y - offset.y };
  }

  function imageResizeHandleAtPoint(
    screenX: number,
    screenY: number,
    layerIdx: number,
  ): ImageResizeHandle | null {
    if (!stageRef) return null;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return null;
    const box = imageLayerScreenBox(layerIdx, t);
    if (!box) return null;
    for (const handle of IMAGE_RESIZE_HANDLES) {
      const corner = box.corners[IMAGE_RESIZE_HANDLE_INDEX[handle]];
      if (Math.hypot(screenX - corner.x, screenY - corner.y) <= HANDLE_SIZE + 4) {
        return handle;
      }
    }
    return null;
  }

  function pointInConvexQuad(
    x: number,
    y: number,
    corners: readonly { x: number; y: number }[],
  ) {
    let sign = 0;
    for (let i = 0; i < corners.length; i += 1) {
      const a = corners[i];
      const b = corners[(i + 1) % corners.length];
      const cross = (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
      if (Math.abs(cross) < 0.001) continue;
      const nextSign = Math.sign(cross);
      if (sign !== 0 && nextSign !== sign) return false;
      sign = nextSign;
    }
    return true;
  }

  function imageLayerContainsPoint(screenX: number, screenY: number, layerIdx: number) {
    if (!stageRef) return false;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return false;
    const box = imageLayerScreenBox(layerIdx, t);
    return box ? pointInConvexQuad(screenX, screenY, box.corners) : false;
  }

  function imageResizeTransformFromPointer(
    handle: ImageResizeHandle,
    origin: ImageTransformValues,
    screenX: number,
    screenY: number,
    preserveAspect: boolean,
  ): ImageTransformValues | null {
    if (!stageRef) return null;
    const artboard = getSelectedArtboard();
    if (!artboard) return null;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return null;
    const point = screenToCanvasPoint(screenX, screenY, t);
    const centerX = artboard.width * 0.5 + origin.tx;
    const centerY = artboard.height * 0.5 + origin.ty;
    const dx = point.x - centerX;
    const dy = point.y - centerY;
    const cos = Math.cos(origin.rotation);
    const sin = Math.sin(origin.rotation);
    const localX = dx * cos + dy * sin;
    const localY = -dx * sin + dy * cos;
    const baseX = handle.includes("left") ? -artboard.width * 0.5 : artboard.width * 0.5;
    const baseY = handle.includes("top")
      ? -artboard.height * 0.5
      : artboard.height * 0.5;
    if (baseX === 0 || baseY === 0) return null;
    let scaleX = Math.max(IMAGE_MIN_SCALE, localX / baseX);
    let scaleY = Math.max(IMAGE_MIN_SCALE, localY / baseY);
    if (preserveAspect) {
      const uniformScale = Math.max(scaleX, scaleY);
      scaleX = uniformScale;
      scaleY = uniformScale;
    }
    return {
      ...origin,
      scale_x: scaleX,
      scale_y: scaleY,
    };
  }

  /** Returns true when the pointer is over the selected image layer's rotation
   *  handle (a small circle below its bottom-center). */
  function imageRotateHandleAtPoint(
    screenX: number,
    screenY: number,
    layerIdx: number,
  ): boolean {
    if (!stageRef) return false;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return false;
    const box = imageLayerScreenBox(layerIdx, t);
    if (!box) return false;
    const handle = imageRotateHandlePoint(box);
    return Math.hypot(screenX - handle.x, screenY - handle.y) <= HANDLE_SIZE + 4;
  }

  /** Draw move/rotate chrome for the selected image layer (committed transform):
   *  bounding box, corner markers, and a rotation handle below bottom-center. */
  function drawImageLayerOverlay(
    ctx: CanvasRenderingContext2D,
    cssWidth: number,
    cssHeight: number,
  ) {
    const idx = selectedImageLayerIdx();
    if (idx < 0) return;
    const t = getViewTransform(cssWidth, cssHeight);
    if (t.scale <= 0) return;
    const box = imageLayerScreenBox(idx, t);
    if (!box) return;
    ctx.save();
    ctx.strokeStyle = "rgba(96, 165, 250, 0.95)";
    ctx.lineWidth = 1.5;
    // Transformed (possibly rotated/scaled) bounding quad.
    ctx.beginPath();
    ctx.moveTo(box.corners[0].x, box.corners[0].y);
    for (let i = 1; i < box.corners.length; i += 1) {
      ctx.lineTo(box.corners[i].x, box.corners[i].y);
    }
    ctx.closePath();
    ctx.stroke();
    ctx.fillStyle = "#60a5fa";
    for (const c of box.corners) {
      ctx.fillRect(c.x - 3, c.y - 3, 6, 6);
    }
    // Rotation handle along the bottom edge's outward normal.
    const handle = imageRotateHandlePoint(box);
    ctx.strokeStyle = "rgba(96, 165, 250, 0.6)";
    ctx.beginPath();
    ctx.moveTo(box.rotateAnchorX, box.rotateAnchorY);
    ctx.lineTo(handle.x, handle.y);
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(handle.x, handle.y, 5, 0, Math.PI * 2);
    ctx.fillStyle = "#60a5fa";
    ctx.fill();
    ctx.restore();
  }

  function getArtboardPlaceholderFill(isLoading: boolean) {
    const container = containerRef();
    if (!container) {
      return isLoading ? "rgba(128, 128, 128, 0.32)" : "rgba(128, 128, 128, 0.18)";
    }
    const styles = getComputedStyle(container);
    const fill = styles
      .getPropertyValue(isLoading ? "--surface-active" : "--surface")
      .trim();
    return (
      fill || (isLoading ? "rgba(128, 128, 128, 0.32)" : "rgba(128, 128, 128, 0.18)")
    );
  }

  function drawLoadingImageOnArtboard(
    ctx: CanvasRenderingContext2D,
    artboard: ArtboardState,
    t: WorldTransform,
  ) {
    const image = loadingArtboardImage();
    if (!image) {
      return;
    }
    const screenX = artboard.worldX * t.scale + t.dx;
    const screenY = artboard.worldY * t.scale + t.dy;
    const screenWidth = artboard.width * t.scale;
    const screenHeight = artboard.height * t.scale;
    if (screenWidth <= 0 || screenHeight <= 0) {
      return;
    }
    const scale = Math.min(
      screenWidth / image.naturalWidth,
      screenHeight / image.naturalHeight,
    );
    const drawWidth = image.naturalWidth * scale;
    const drawHeight = image.naturalHeight * scale;
    const drawX = screenX + (screenWidth - drawWidth) * 0.5;
    const drawY = screenY + (screenHeight - drawHeight) * 0.5;
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(image, drawX, drawY, drawWidth, drawHeight);
  }

  /** Apply any in-flight drag offset to a text layer's snapshot bbox so the
   *  selection rectangle tracks the pointer between commit and refresh. Empty
   *  text has no layout-derived bbox, so synthesize a small editable box at the
   *  text origin; otherwise deleting all text would remove the viewport editor. */
  function baseTextBounds(layerIdx: number): WorldRect | null {
    const layer = state.layers[layerIdx];
    if (layer?.kind !== "text" || !layer.text) return null;
    return (
      layer.text.bounds ?? {
        x: layer.text.transform.tx,
        y: layer.text.transform.ty,
        width: Math.max(48, layer.text.style.max_width ?? layer.text.style.size_px * 4),
        height: Math.max(
          24,
          layer.text.style.size_px * Math.max(1, layer.text.style.line_height),
        ),
      }
    );
  }

  function effectiveTextBounds(layerIdx: number) {
    const b = baseTextBounds(layerIdx);
    if (!b) return null;
    const draft = draftTextOffset();
    const dx = draft && draft.layerIdx === layerIdx ? draft.dx : 0;
    const dy = draft && draft.layerIdx === layerIdx ? draft.dy : 0;
    return { x: b.x + dx, y: b.y + dy, width: b.width, height: b.height };
  }

  function textLayerTransform(layerIdx: number): TextTransformValues | null {
    const draft = draftTextTransform();
    if (draft && draft.layerIdx === layerIdx) return draft.transform;
    const layer = state.layers[layerIdx];
    return layer?.kind === "text" ? (layer.text?.transform ?? null) : null;
  }

  function textLayerCanvasBounds(
    layerIdx: number,
    offset: { dx: number; dy: number } = { dx: 0, dy: 0 },
  ): WorldRect | null {
    const bounds = baseTextBounds(layerIdx);
    const transform = textLayerTransform(layerIdx);
    if (!bounds || !transform) return null;
    const movedBounds = {
      x: bounds.x + offset.dx,
      y: bounds.y + offset.dy,
      width: bounds.width,
      height: bounds.height,
    };
    return transformedRectBounds(
      movedBounds,
      {
        x: movedBounds.x + movedBounds.width * 0.5,
        y: movedBounds.y + movedBounds.height * 0.5,
      },
      transform,
    );
  }

  function layerSnapTargets(excludedLayerIdx: number): SnapTarget[] {
    const targets: SnapTarget[] = [];
    for (let idx = 0; idx < state.layers.length; idx += 1) {
      if (idx === excludedLayerIdx) continue;
      const layer = state.layers[idx];
      if (!layer.visible) continue;
      const bounds =
        layer.kind === "image"
          ? imageLayerCanvasBounds(idx)
          : layer.kind === "text"
            ? textLayerCanvasBounds(idx)
            : null;
      if (!bounds || bounds.width <= 0 || bounds.height <= 0) continue;
      targets.push({
        id: `layer:${idx}`,
        bounds: rectToWorld(bounds),
      });
    }
    return targets;
  }

  function snapCanvasRectToGuides(
    canvasBounds: WorldRect,
    excludedLayerIdx: number,
  ): { dx: number; dy: number; guides: SnapGuide[] } {
    if (!stageRef) return { dx: 0, dy: 0, guides: [] };
    const screen = {
      width: stageRef.clientWidth,
      height: stageRef.clientHeight,
    };
    if (screen.width <= 0 || screen.height <= 0) {
      return { dx: 0, dy: 0, guides: [] };
    }
    const camera = selectedViewportCamera();
    const fit = selectedViewportFit();
    const transform = buildTransform(camera, screen, fit);
    if (transform.scale <= 0) return { dx: 0, dy: 0, guides: [] };

    const guides = computeSnapGuides({
      camera,
      screen,
      fit,
      artboards: state.artboards.map((artboard) => ({
        worldX: artboard.worldX,
        worldY: artboard.worldY,
        width: artboard.width,
        height: artboard.height,
      })),
      targets: layerSnapTargets(excludedLayerIdx),
      radiusPx: 96,
    });
    return snapRectToGuides({
      bounds: rectToWorld(canvasBounds),
      guides,
      threshold: SNAP_GUIDE_THRESHOLD_PX / transform.scale,
    });
  }

  function textLayerScreenBox(layerIdx: number, t: WorldTransform) {
    const bounds = effectiveTextBounds(layerIdx);
    const tr = textLayerTransform(layerIdx);
    if (!bounds || !tr) return null;
    const cx = bounds.x + bounds.width * 0.5;
    const cy = bounds.y + bounds.height * 0.5;
    const scaleX = tr.scale_x || 1;
    const scaleY = tr.scale_y || 1;
    const cos = Math.cos(tr.rotation);
    const sin = Math.sin(tr.rotation);
    const toScreen = (x: number, y: number) => {
      const ux = (x - cx) * scaleX;
      const uy = (y - cy) * scaleY;
      const canvasX = cx + ux * cos - uy * sin;
      const canvasY = cy + ux * sin + uy * cos;
      return worldToScreen(toWorldX(canvasX), toWorldY(canvasY), t);
    };
    const corners = [
      toScreen(bounds.x, bounds.y),
      toScreen(bounds.x + bounds.width, bounds.y),
      toScreen(bounds.x + bounds.width, bounds.y + bounds.height),
      toScreen(bounds.x, bounds.y + bounds.height),
    ];
    const center = worldToScreen(toWorldX(cx), toWorldY(cy), t);
    const rotateAnchorX = (corners[2].x + corners[3].x) * 0.5;
    const rotateAnchorY = (corners[2].y + corners[3].y) * 0.5;
    let nx = -(corners[3].y - corners[2].y);
    let ny = corners[3].x - corners[2].x;
    const nlen = Math.hypot(nx, ny) || 1;
    nx /= nlen;
    ny /= nlen;
    if ((rotateAnchorX - center.x) * nx + (rotateAnchorY - center.y) * ny < 0) {
      nx = -nx;
      ny = -ny;
    }
    return {
      corners,
      centerX: center.x,
      centerY: center.y,
      rotateAnchorX,
      rotateAnchorY,
      rotateNormalX: nx,
      rotateNormalY: ny,
    };
  }

  function textRotateHandlePoint(
    box: NonNullable<ReturnType<typeof textLayerScreenBox>>,
  ) {
    return {
      x: box.rotateAnchorX + box.rotateNormalX * IMAGE_ROTATE_HANDLE_OFFSET,
      y: box.rotateAnchorY + box.rotateNormalY * IMAGE_ROTATE_HANDLE_OFFSET,
    };
  }

  function textRotateHandleAtPoint(screenX: number, screenY: number, layerIdx: number) {
    if (!stageRef) return false;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return false;
    const box = textLayerScreenBox(layerIdx, t);
    if (!box) return false;
    const handle = textRotateHandlePoint(box);
    return Math.hypot(screenX - handle.x, screenY - handle.y) <= HANDLE_SIZE + 4;
  }

  /** Topmost text layer (in render order) whose canvas-pixel bbox contains
   *  the given image-pixel point. Returns the layer index, or `null`. */
  function textLayerAtImagePoint(imgX: number, imgY: number) {
    for (let i = state.layers.length - 1; i >= 0; i--) {
      const layer = state.layers[i];
      if (layer.kind !== "text" || !layer.visible) continue;
      const b = effectiveTextBounds(i);
      const tr = textLayerTransform(i);
      if (!b || !tr) continue;
      const pad = TEXT_HANDLE_PADDING;
      const cx = b.x + b.width * 0.5;
      const cy = b.y + b.height * 0.5;
      const cos = Math.cos(-tr.rotation);
      const sin = Math.sin(-tr.rotation);
      const scaleX = tr.scale_x || 1;
      const scaleY = tr.scale_y || 1;
      const dx = imgX - cx;
      const dy = imgY - cy;
      const localX = cx + (dx * cos - dy * sin) / scaleX;
      const localY = cy + (dx * sin + dy * cos) / scaleY;
      if (
        localX >= b.x - pad &&
        localX <= b.x + b.width + pad &&
        localY >= b.y - pad &&
        localY <= b.y + b.height + pad
      ) {
        return i;
      }
    }
    return null;
  }

  function textLayerAtScreenPoint(sx: number, sy: number) {
    if (!stageRef) return null;
    const transform = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (transform.scale <= 0) return null;
    const world = screenToWorld(sx, sy, transform);
    return textLayerAtImagePoint(
      world.x - getViewWorldOffset().x,
      world.y - getViewWorldOffset().y,
    );
  }

  function startTextEditing(layerIdx: number, options: { selectAll?: boolean } = {}) {
    const layer = state.layers[layerIdx];
    if (layer?.kind !== "text" || !layer.text) return;
    if (state.selectedLayerIdx !== layerIdx) {
      setState("selectedLayerId", layer.id);
      setState("selectedLayerPart", "layer");
    }
    setDraftTextContent({ layerIdx, content: layer.text.content });
    setEditingTextLayerIdx(layerIdx);
    queueMicrotask(() => {
      textEditorRef?.focus();
      if (options.selectAll) {
        textEditorRef?.select();
      } else {
        textEditorRef?.setSelectionRange(
          textEditorRef.value.length,
          textEditorRef.value.length,
        );
      }
    });
  }

  async function finishTextEditing(
    options: { commit?: boolean; focusStage?: boolean } = {},
  ) {
    const idx = editingTextLayerIdx();
    const draft = draftTextContent();
    setEditingTextLayerIdx(null);
    setDraftTextContent(null);
    if (options.focusStage) {
      stageRef?.focus();
    }
    if (idx === null || draft?.layerIdx !== idx || options.commit === false) {
      return;
    }
    const layer = state.layers[idx];
    if (layer?.kind !== "text" || !layer.text || layer.text.content === draft.content) {
      return;
    }
    await layers.updateTextContent(layer.id, draft.content);
  }

  const editingTextContent = createMemo(() => {
    const idx = editingTextLayerIdx();
    if (idx === null) return "";
    const draft = draftTextContent();
    if (draft?.layerIdx === idx) return draft.content;
    return state.layers[idx]?.text?.content ?? "";
  });

  function startTextMoveAtPoint(pointerId: number, sx: number, sy: number) {
    if (!stageRef) return false;
    const tView = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (tView.scale <= 0) return false;
    const world = screenToWorld(sx, sy, tView);
    const imgX = world.x - getViewWorldOffset().x;
    const imgY = world.y - getViewWorldOffset().y;
    const hitIdx = textLayerAtImagePoint(imgX, imgY);
    if (hitIdx === null) return false;
    const layer = state.layers[hitIdx];
    const tx = layer.text?.transform.tx ?? 0;
    const ty = layer.text?.transform.ty ?? 0;
    if (state.selectedLayerIdx !== hitIdx) {
      setState("selectedLayerId", layer.id);
      setState("selectedLayerPart", "layer");
    }
    gesture = {
      kind: "text_move",
      pointerId,
      layerIdx: hitIdx,
      startImgX: imgX,
      startImgY: imgY,
      originTx: tx,
      originTy: ty,
    };
    setDraftTextOffset({ layerIdx: hitIdx, dx: 0, dy: 0 });
    stageRef.setPointerCapture(pointerId);
    requestDraw();
    return true;
  }

  async function createTextLayerAtScreenPoint(
    sx: number,
    sy: number,
    artboardId: string,
  ) {
    if (!stageRef) return;
    if (artboardId !== state.selectedArtboardId) {
      await image.selectArtboard(artboardId);
    }
    const tView = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (tView.scale <= 0) return;
    const point = screenToCanvasPoint(sx, sy, tView);
    const list = fonts();
    const fontId = list.find((f) => f.is_default)?.font_id ?? 0;
    const layerIdx = await layers.addTextLayer(
      "Text",
      fontId,
      120,
      state.layers.length,
    );
    await layers.setTextTransform(layerIdx, {
      tx: point.x,
      ty: point.y,
      scale_x: 1,
      scale_y: 1,
      rotation: 0,
    });
    await refetchFonts();
    startTextEditing(layerIdx, { selectAll: true });
    setViewportTool("select");
  }

  const textEditorStyle = createMemo(() => {
    const container = containerRef();
    const idx = editingTextLayerIdx();
    if (!container || idx === null) return null;
    const layer = state.layers[idx];
    if (layer?.kind !== "text" || !layer.text) return null;
    const bounds = effectiveTextBounds(idx);
    const textTransform = textLayerTransform(idx);
    if (!bounds || !textTransform) return null;
    const transform = getViewTransform(container.clientWidth, container.clientHeight);
    if (transform.scale <= 0) return null;
    const topLeft = worldToScreen(toWorldX(bounds.x), toWorldY(bounds.y), transform);
    const bottomRight = worldToScreen(
      toWorldX(bounds.x + bounds.width),
      toWorldY(bounds.y + bounds.height),
      transform,
    );
    const style = layer.text.style;
    const font = fonts().find((candidate) => candidate.font_id === style.font_id);
    const width = Math.max(24, bottomRight.x - topLeft.x);
    const height = Math.max(style.size_px * transform.scale, bottomRight.y - topLeft.y);
    const scaleX = textTransform.scale_x || 1;
    const scaleY = textTransform.scale_y || 1;
    const css: Record<string, string> = {
      left: `${topLeft.x}px`,
      top: `${topLeft.y}px`,
      width: `${width}px`,
      height: `${height}px`,
      color: "transparent",
      "caret-color": textColorToCss(style.color, Math.max(layer.opacity, 0.6)),
      "font-family": font?.family
        ? `"${font.family.replace(/"/g, '\\"')}", sans-serif`
        : "sans-serif",
      "font-size": `${Math.max(1, style.size_px * transform.scale)}px`,
      "font-style": style.italic ? "italic" : "normal",
      "font-weight": String(style.weight),
      "letter-spacing": `${style.letter_spacing * transform.scale}px`,
      "line-height": `${style.size_px * style.line_height * transform.scale}px`,
      "text-align": style.align === "justify" ? "justify" : style.align,
      transform: `rotate(${textTransform.rotation}rad) scale(${scaleX}, ${scaleY})`,
      "transform-origin": "center center",
    };
    return css;
  });

  createEffect(() => {
    const idx = editingTextLayerIdx();
    if (idx === null) return;
    if (state.layers[idx]?.kind !== "text") {
      setEditingTextLayerIdx(null);
      setDraftTextContent(null);
    }
  });

  createEffect(() => {
    editingTextLayerIdx();
    textEditorStyle();
    queueMicrotask(() => {
      if (document.activeElement === textEditorRef) return;
      if (editingTextLayerIdx() !== null) textEditorRef?.focus();
    });
  });

  /** Selection rectangle around the currently-selected text layer, drawn in
   *  stage-screen space using the same canvas→world transform as the artboard
   *  chrome. */
  function drawTextOverlay(
    ctx: CanvasRenderingContext2D,
    cssWidth: number,
    cssHeight: number,
  ) {
    const idx = state.selectedLayerIdx;
    if (idx < 0) return;
    const layer = state.layers[idx];
    if (layer?.kind !== "text") return;
    const t = getViewTransform(cssWidth, cssHeight);
    if (t.scale <= 0) return;
    const box = textLayerScreenBox(idx, t);
    if (!box) return;
    ctx.save();
    ctx.strokeStyle = "rgba(96, 165, 250, 0.95)";
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.moveTo(box.corners[0].x, box.corners[0].y);
    for (let i = 1; i < box.corners.length; i += 1) {
      ctx.lineTo(box.corners[i].x, box.corners[i].y);
    }
    ctx.closePath();
    ctx.stroke();
    ctx.fillStyle = "#60a5fa";
    for (const corner of box.corners) {
      ctx.fillRect(corner.x - 3, corner.y - 3, 6, 6);
    }
    const handle = textRotateHandlePoint(box);
    ctx.strokeStyle = "rgba(96, 165, 250, 0.6)";
    ctx.beginPath();
    ctx.moveTo(box.rotateAnchorX, box.rotateAnchorY);
    ctx.lineTo(handle.x, handle.y);
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(handle.x, handle.y, 5, 0, Math.PI * 2);
    ctx.fillStyle = "#60a5fa";
    ctx.fill();
    ctx.restore();
  }

  /** Position the floating text controls over the selected text layer's box,
   *  or hide them when no text layer is selected. Mirrors `drawTextOverlay`'s
   *  geometry but drives a DOM element instead of canvas pixels. */
  function syncTextControls(cssWidth: number, cssHeight: number) {
    const anchor = textControlsAnchor;
    const layerLayer = textControlsLayer;
    if (!anchor || !layerLayer) return;
    const idx = state.selectedLayerIdx;
    const layer = state.layers[idx];
    const bounds = layer?.kind === "text" ? effectiveTextBounds(idx) : null;
    if (!bounds) {
      anchor.setVisible(false);
      return;
    }
    const transform = getViewTransform(cssWidth, cssHeight);
    const topStart = worldToScreen(toWorldX(bounds.x), toWorldY(bounds.y), transform);
    const bottomStart = worldToScreen(
      toWorldX(bounds.x),
      toWorldY(bounds.y + bounds.height),
      transform,
    );
    const topGap = 48;
    const bottomGap = 40;
    const placeBelow = topStart.y < topGap && bottomStart.y + bottomGap <= cssHeight;
    anchor.setOptions({
      anchor: { x: 0, y: placeBelow ? 1 : 0 },
      origin: { x: 0, y: placeBelow ? 0 : 1 },
      offset: { x: 0, y: placeBelow ? 12 : -12 },
      hideWhenOffscreen: false,
    });
    const offset = getViewWorldOffset();
    anchor.setTarget({
      artboard: { worldX: offset.x, worldY: offset.y, width: 0, height: 0 },
      x: bounds.x,
      y: bounds.y,
      width: bounds.width,
      height: bounds.height,
    });
    anchor.setVisible(true);
    layerLayer.sync(transform);
  }

  function drawFrame() {
    const container = containerRef();
    if (!canvasRef || !container) return;
    const ctx = canvasRef.getContext("2d");
    if (!ctx) return;
    const cssWidth = Math.max(1, Math.floor(container.clientWidth));
    const cssHeight = Math.max(1, Math.floor(container.clientHeight));
    const devicePixelRatio = window.devicePixelRatio || 1;
    const pixelWidth = Math.max(1, Math.floor(cssWidth * devicePixelRatio));
    const pixelHeight = Math.max(1, Math.floor(cssHeight * devicePixelRatio));
    if (canvasRef.width !== pixelWidth || canvasRef.height !== pixelHeight) {
      canvasRef.width = pixelWidth;
      canvasRef.height = pixelHeight;
    }
    ctx.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, 0, 0);
    ctx.clearRect(0, 0, cssWidth, cssHeight);

    const t = getViewTransform(cssWidth, cssHeight);
    let visibleArtboardIds: string[] = [];
    const selectedArtboard = getSelectedArtboard();
    if (selectedArtboard) {
      visibleArtboardIds = state.artboards
        .filter((artboard) => {
          const sx = artboard.worldX * t.scale + t.dx;
          const sy = artboard.worldY * t.scale + t.dy;
          const sw = artboard.width * t.scale;
          const sh = artboard.height * t.scale;
          return sx + sw > 0 && sy + sh > 0 && sx < cssWidth && sy < cssHeight;
        })
        .map((artboard) => artboard.id);
      for (const artboard of state.artboards) {
        const worldArtboard = {
          worldX: artboard.worldX,
          worldY: artboard.worldY,
          width: artboard.width,
          height: artboard.height,
        };
        const isSelected = artboard.id === selectedArtboard.id;
        const clip = isSelected ? { ...getDraftFrame(), rotation: 0 } : undefined;
        const visibleBackdrop = isSelected
          ? (image.backdropTile() ?? artboard.backdropTile)
          : artboard.backdropTile;
        const visiblePreview = isSelected
          ? (image.previewTile() ?? artboard.previewTile)
          : null;
        const sx = worldArtboard.worldX * t.scale + t.dx;
        const sy = worldArtboard.worldY * t.scale + t.dy;
        const sw = worldArtboard.width * t.scale;
        const sh = worldArtboard.height * t.scale;
        if (!visibleBackdrop && !visiblePreview) {
          ctx.fillStyle = getArtboardPlaceholderFill(isSelected && state.isLoading);
          ctx.fillRect(sx, sy, sw, sh);
          if (isSelected && state.isLoading && state.loadingMediaSrc) {
            drawLoadingImageOnArtboard(ctx, artboard, t);
          }
        }
        compositeArtboard(ctx, worldArtboard, visibleBackdrop, visiblePreview, t, clip);
        // Screen rect of the artboard frame (the output region). For the
        // selected artboard this tracks the in-progress resize draft.
        const frame = isSelected ? getDraftFrame() : artboard.frame;
        const ffx = (artboard.worldX + frame.x) * t.scale + t.dx;
        const ffy = (artboard.worldY + frame.y) * t.scale + t.dy;
        const ffw = frame.width * t.scale;
        const ffh = frame.height * t.scale;
        // Always draw a 1px border around the artboard frame.
        ctx.save();
        ctx.strokeStyle = "rgba(148, 148, 148, 0.7)";
        ctx.lineWidth = 1;
        ctx.strokeRect(ffx, ffy, ffw, ffh);
        ctx.restore();
      }
    }
    syncArtboardChrome(t, visibleArtboardIds);

    if (activeSnapGuides.length > 0) {
      drawSnapGuides(ctx, activeSnapGuides, getViewTransform(cssWidth, cssHeight), {
        width: cssWidth,
        height: cssHeight,
      });
    }
    drawFrameOverlay(ctx, cssWidth, cssHeight);
    drawImageLayerOverlay(ctx, cssWidth, cssHeight);
    drawMaskOverlay(ctx, cssWidth, cssHeight);
    drawTextOverlay(ctx, cssWidth, cssHeight);
    syncTextControls(cssWidth, cssHeight);
  }

  // Coalesce redraws to one per display frame. Pointer handlers and store
  // writes can each request a draw several times per event; drawing
  // synchronously every time made interactions trail the pointer. The draw
  // runs tracked, so any signal it reads schedules the next frame on change.
  let drawRequest = 0;
  const trackDraw = createReaction(() => requestDraw());
  function requestDraw() {
    if (drawRequest !== 0) return;
    drawRequest = requestAnimationFrame(() => {
      drawRequest = 0;
      trackDraw(drawFrame);
    });
  }
  onCleanup(() => cancelAnimationFrame(drawRequest));

  createEffect(() => {
    state.viewportScreenWidth;
    state.viewportScreenHeight;
    state.viewportZoom;
    state.viewportCenterX;
    state.viewportCenterY;
    state.selectedLayerIdx;
    state.selectedLayerPart;
    state.selectedArtboardId;
    state.layers;
    state.artboards;
    state.loadingMediaSrc;
    image.backdropTile();
    image.previewTile();
    loadingArtboardImage();
    draftTextOffset();
    draftTextTransform();
    draftImageTransform();
    state.frameDraft;
    whiteBalancePickerLayerId();
    viewportTool();
    brushOverlay.canvas();
    requestDraw();
  });

  // Mount the artboard chrome overlay once the stage container exists. The
  // title and close buttons are regular DOM controls positioned by artboard
  // anchors.
  createEffect(() => {
    const container = containerRef();
    if (!container || artboardChromeLayer) return;
    const overlay = createAnchorLayer();
    overlay.root.style.zIndex = "10";
    container.appendChild(overlay.root);
    const ratingElement = document.createElement("div");
    disposeArtboardRating = render(
      () => (
        <MediaRating
          rating={rating.rating()}
          pending={rating.saving()}
          onChange={(next) => void rating.setRating(next)}
        />
      ),
      ratingElement,
    );
    artboardRatingElement = ratingElement;
    artboardChromeLayer = overlay;
    requestDraw();
  });

  // Mount the text controls overlay once the stage container exists. The anchor
  // element is owned by the overlay layer; we render the Solid control into it
  // and let `syncTextControls` position it each frame.
  createEffect(() => {
    const container = containerRef();
    if (!container || textControlsLayer) return;
    const overlay = createAnchorLayer();
    overlay.root.style.zIndex = "20";
    container.appendChild(overlay.root);
    const anchor = overlay.add(
      {
        artboard: { worldX: 0, worldY: 0, width: 0, height: 0 },
        x: 0,
        y: 0,
        width: 0,
        height: 0,
      },
      { placement: "top", offset: { x: 0, y: -12 }, hideWhenOffscreen: true },
    );
    anchor.setVisible(false);
    disposeTextControls = render(
      () => <TextQuickControls layerIdx={() => state.selectedLayerIdx} />,
      anchor.element,
    );
    textControlsLayer = overlay;
    textControlsAnchor = anchor;
    requestDraw();
  });

  onCleanup(() => {
    for (const entry of artboardChromeAnchors.values()) {
      entry.cleanup();
    }
    artboardChromeAnchors.clear();
    disposeArtboardRating?.();
    artboardRatingElement = null;
    artboardChromeLayer?.destroy();
    artboardChromeLayer = null;
    disposeTextControls?.();
    textControlsLayer?.destroy();
    textControlsLayer = null;
    textControlsAnchor = null;
  });

  createEffect(() => {
    const src = state.loadingMediaSrc;
    if (!src) {
      setLoadingArtboardImage(null);
      return;
    }
    let cancelled = false;
    const image = new Image();
    image.decoding = "async";
    image.onload = () => {
      if (!cancelled) {
        setLoadingArtboardImage(image);
      }
    };
    image.onerror = () => {
      if (!cancelled) {
        setLoadingArtboardImage(null);
      }
    };
    image.src = src;
    onCleanup(() => {
      cancelled = true;
    });
  });

  createEffect(() => {
    const element = containerRef();
    if (!element) return;

    let frame = 0;
    let timeout: ReturnType<typeof setTimeout> | null = null;

    const flush = () => {
      frame = 0;
      timeout = null;
      image.setViewportScreenSize(element.clientWidth, element.clientHeight);
    };

    flush();

    const observer = new ResizeObserver(() => {
      if (frame !== 0) cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        frame = 0;
        if (timeout !== null) clearTimeout(timeout);
        timeout = setTimeout(flush, 60);
      });
    });
    observer.observe(element);

    onCleanup(() => {
      observer.disconnect();
      if (frame !== 0) cancelAnimationFrame(frame);
      if (timeout !== null) clearTimeout(timeout);
    });
  });

  function artboardAtPoint(sx: number, sy: number): ArtboardState | null {
    if (!stageRef) return null;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    for (let idx = state.artboards.length - 1; idx >= 0; idx -= 1) {
      const artboard = state.artboards[idx];
      const x = artboard.worldX * t.scale + t.dx;
      const y = artboard.worldY * t.scale + t.dy;
      const width = artboard.width * t.scale;
      const height = artboard.height * t.scale;
      if (sx >= x && sx <= x + width && sy >= y && sy <= y + height) {
        return artboard;
      }
    }
    return null;
  }

  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    if (!stageRef) {
      throw new Error("viewport stage is required for wheel zoom");
    }
    const deltaModeScale =
      e.deltaMode === WheelEvent.DOM_DELTA_LINE
        ? 16
        : e.deltaMode === WheelEvent.DOM_DELTA_PAGE
          ? (stageRef?.clientHeight ?? 1)
          : 1;
    const delta = e.deltaY * deltaModeScale;
    const rect = stageRef.getBoundingClientRect();
    image.zoomViewport(delta, e.ctrlKey, e.clientX - rect.left, e.clientY - rect.top);
    lastStagePointer = { x: e.clientX, y: e.clientY };
    updateViewportToneFromPointer(e.clientX, e.clientY);
  };

  const onPointerDown = (e: PointerEvent) => {
    if (!stageRef) {
      throw new Error("viewport stage is required for pointer interaction");
    }
    activeSnapGuides = [];
    const rect = stageRef.getBoundingClientRect();
    if (editingTextLayerIdx() !== null) {
      const hitIdx = textLayerAtScreenPoint(e.clientX - rect.left, e.clientY - rect.top);
      if (hitIdx !== editingTextLayerIdx()) {
        void finishTextEditing().catch(handleViewportArtboardActionError);
      }
    }
    if (e.button === 0 && whiteBalancePickerLayerId() !== null) {
      e.preventDefault();
      lastStagePointer = { x: e.clientX, y: e.clientY };
      updateViewportToneFromPointer(e.clientX, e.clientY);
      if (applyWhiteBalancePick(e.clientX, e.clientY)) {
        return;
      }
    }
    const clickedArtboard = artboardAtPoint(e.clientX - rect.left, e.clientY - rect.top);
    lastStagePointer = { x: e.clientX, y: e.clientY };
    activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (e.button === 0 && viewportTool() === "text" && clickedArtboard) {
      e.preventDefault();
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      const hitIdx = textLayerAtScreenPoint(sx, sy);
      if (hitIdx !== null) {
        startTextEditing(hitIdx);
        setViewportTool("select");
        return;
      }
      void createTextLayerAtScreenPoint(sx, sy, clickedArtboard.id).catch(
        handleViewportArtboardActionError,
      );
      return;
    }
    // Brush painting takes precedence over the image-transform gestures below:
    // while the brush is live, a click is always a stroke. The brush mask is
    // created lazily here on the first stroke if the layer has none yet.
    if (brushPaintingActive() && e.button === 0 && state.layers[state.selectedLayerIdx]) {
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale > 0) {
        const sx = e.clientX - rect.left;
        const sy = e.clientY - rect.top;
        const world = screenToWorld(sx, sy, t);
        const imgX = world.x - getViewWorldOffset().x;
        const imgY = world.y - getViewWorldOffset().y;
        const erase = e.altKey;
        ensureBrushMaskForPainting(state.selectedLayerIdx);
        brushOverlay.stamp(imgX, imgY, brushSize(), brushSoftness(), erase);
        stampBrushMaskAt(state.selectedLayerIdx, imgX, imgY, erase);
        gesture = {
          kind: "brush_paint",
          pointerId: e.pointerId,
          lastImgX: imgX,
          lastImgY: imgY,
          erase,
        };
        stageRef.setPointerCapture(e.pointerId);
        requestDraw();
        return;
      }
    }
    // Precedence: (1) image transform handles, (2) frame resize handle,
    // (3) image move (interior of artboard, image layer selected). All are
    // left-button.
    if (e.button === 0) {
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      const imageIdx = selectedImageLayerIdx();
      if (imageIdx >= 0) {
        const resizeHandle = imageResizeHandleAtPoint(sx, sy, imageIdx);
        if (resizeHandle) {
          const origin = imageLayerTransform(imageIdx);
          gesture = {
            kind: "image_resize",
            pointerId: e.pointerId,
            layerIdx: imageIdx,
            handle: resizeHandle,
            origin,
          };
          setDraftImageTransform({
            layerIdx: imageIdx,
            transform: origin,
          });
          stageRef.setPointerCapture(e.pointerId);
          requestDraw();
          return;
        }
        if (imageRotateHandleAtPoint(sx, sy, imageIdx)) {
          const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
          const box = imageLayerScreenBox(imageIdx, t);
          if (box) {
            const startAngle = Math.atan2(sy - box.centerY, sx - box.centerX);
            gesture = {
              kind: "image_rotate",
              pointerId: e.pointerId,
              layerIdx: imageIdx,
              centerX: box.centerX,
              centerY: box.centerY,
              startAngle,
              origin: imageLayerTransform(imageIdx),
            };
            setDraftImageTransform({
              layerIdx: imageIdx,
              transform: imageLayerTransform(imageIdx),
            });
            stageRef.setPointerCapture(e.pointerId);
            requestDraw();
            return;
          }
        }
      }
      if (clickedArtboard && startTextMoveAtPoint(e.pointerId, sx, sy)) {
        return;
      }
      // Frame resize handles are only active when the image layer is selected.
      const frameHit = selectedImageLayerIdx() >= 0 ? frameHandleAtPoint(sx, sy) : null;
      if (frameHit && frameHit !== "move") {
        useFrame().startDraft();
        gesture = {
          kind: "frame_resize",
          pointerId: e.pointerId,
          handle: frameHit,
          startX: sx,
          startY: sy,
          startFrame: { ...getSelectedFrame() },
        };
        stageRef.setPointerCapture(e.pointerId);
        requestDraw();
        return;
      }
      if (imageIdx >= 0) {
        if (imageLayerContainsPoint(sx, sy, imageIdx)) {
          gesture = {
            kind: "image_move",
            pointerId: e.pointerId,
            layerIdx: imageIdx,
            startX: sx,
            startY: sy,
            origin: imageLayerTransform(imageIdx),
          };
          setDraftImageTransform({
            layerIdx: imageIdx,
            transform: imageLayerTransform(imageIdx),
          });
          stageRef.setPointerCapture(e.pointerId);
          requestDraw();
          return;
        }
      }
    }
    if (activeMask()) {
      const rect = stageRef.getBoundingClientRect();
      const handle = maskHandleAtPoint(e.clientX - rect.left, e.clientY - rect.top);
      if (handle) {
        const params = activeMask()!;
        gesture = {
          kind: "mask",
          pointerId: e.pointerId,
          handle,
          startX: e.clientX,
          startY: e.clientY,
          params: { ...params },
        };
        stageRef.setPointerCapture(e.pointerId);
        requestDraw();
        return;
      }
    }
    if (activePointers.size === 2) {
      if (gesture?.kind === "artboard" && stageRef.hasPointerCapture(gesture.pointerId)) {
        stageRef.releasePointerCapture(gesture.pointerId);
      }
      const [p1, p2] = [...activePointers.values()];
      const dist = Math.hypot(p2.x - p1.x, p2.y - p1.y);
      const midX = (p1.x + p2.x) / 2;
      const midY = (p1.y + p2.y) / 2;
      gesture = { kind: "pinch", dist, midX, midY };
      return;
    }
    if (clickedArtboard && e.button === 0) {
      // Text-layer interaction: hit-test the current selected artboard's text
      // layers in canvas-pixel space. A hit starts a drag (selecting first if
      // needed); a miss over the artboard clears any selected text layer so
      // the next gesture falls through to pan, matching Figma's empty-canvas
      // click-to-deselect.
      const tView = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (tView.scale > 0) {
        const sx = e.clientX - rect.left;
        const sy = e.clientY - rect.top;
        const selectedTextIdx =
          state.layers[state.selectedLayerIdx]?.kind === "text"
            ? state.selectedLayerIdx
            : -1;
        if (selectedTextIdx >= 0 && textRotateHandleAtPoint(sx, sy, selectedTextIdx)) {
          const box = textLayerScreenBox(selectedTextIdx, tView);
          const origin = state.layers[selectedTextIdx]?.text?.transform;
          if (box && origin) {
            const startAngle = Math.atan2(sy - box.centerY, sx - box.centerX);
            gesture = {
              kind: "text_rotate",
              pointerId: e.pointerId,
              layerIdx: selectedTextIdx,
              centerX: box.centerX,
              centerY: box.centerY,
              startAngle,
              origin,
            };
            setDraftTextTransform({ layerIdx: selectedTextIdx, transform: origin });
            stageRef.setPointerCapture(e.pointerId);
            requestDraw();
            return;
          }
        }
        const world = screenToWorld(sx, sy, tView);
        const imgX = world.x - getViewWorldOffset().x;
        const imgY = world.y - getViewWorldOffset().y;
        const hitIdx = textLayerAtImagePoint(imgX, imgY);
        if (hitIdx !== null) {
          const layer = state.layers[hitIdx];
          const tx = layer.text?.transform.tx ?? 0;
          const ty = layer.text?.transform.ty ?? 0;
          if (state.selectedLayerIdx !== hitIdx) {
            setState("selectedLayerId", layer.id);
            setState("selectedLayerPart", "layer");
          }
          gesture = {
            kind: "text_move",
            pointerId: e.pointerId,
            layerIdx: hitIdx,
            startImgX: imgX,
            startImgY: imgY,
            originTx: tx,
            originTy: ty,
          };
          setDraftTextOffset({ layerIdx: hitIdx, dx: 0, dy: 0 });
          stageRef.setPointerCapture(e.pointerId);
          requestDraw();
          return;
        }
        const sel = state.layers[state.selectedLayerIdx];
        if (sel?.kind === "text") {
          setState("selectedLayerId", null);
        }
      }
    }
    if (clickedArtboard) {
      gesture = {
        kind: "pan",
        x: e.clientX,
        y: e.clientY,
        startX: e.clientX,
        startY: e.clientY,
        moved: false,
        tapArtboardId: e.button === 0 ? clickedArtboard.id : null,
      };
      return;
    }
    gesture = {
      kind: "pan",
      x: e.clientX,
      y: e.clientY,
      startX: e.clientX,
      startY: e.clientY,
      moved: false,
      tapArtboardId: null,
    };
  };

  const onDoubleClick = (e: MouseEvent) => {
    if (!stageRef) return;
    const rect = stageRef.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const hitIdx = textLayerAtScreenPoint(sx, sy);
    if (hitIdx !== null) {
      e.preventDefault();
      e.stopPropagation();
      startTextEditing(hitIdx);
      return;
    }
    image.resetViewport();
  };

  const onPointerMove = (e: PointerEvent) => {
    if (!stageRef) return;
    lastStagePointer = { x: e.clientX, y: e.clientY };
    activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    updateViewportToneFromPointer(e.clientX, e.clientY);
    if (!gesture) return;
    if (gesture.kind === "brush_paint") {
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale <= 0) return;
      const rect = stageRef.getBoundingClientRect();
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      const world = screenToWorld(sx, sy, t);
      const imgX = world.x - getViewWorldOffset().x;
      const imgY = world.y - getViewWorldOffset().y;
      // Interpolate stamps along the path to avoid gaps at high speed. Stamps
      // are placed at fixed `spacing` intervals and the leftover distance is
      // carried into the next move event (by anchoring `lastImg` at the final
      // stamp) so spacing stays consistent across events rather than collapsing
      // to a single endpoint stamp on short segments.
      const dx = imgX - gesture.lastImgX;
      const dy = imgY - gesture.lastImgY;
      const dist = Math.hypot(dx, dy);
      const spacing = Math.max(1, brushSize() * 0.3);
      if (dist >= spacing) {
        const { erase } = gesture;
        const ux = dx / dist;
        const uy = dy / dist;
        let d = spacing;
        for (; d <= dist; d += spacing) {
          const ix = gesture.lastImgX + ux * d;
          const iy = gesture.lastImgY + uy * d;
          brushOverlay.stamp(ix, iy, brushSize(), brushSoftness(), erase);
          stampBrushMaskAt(state.selectedLayerIdx, ix, iy, erase);
        }
        const lastD = d - spacing;
        gesture = {
          kind: "brush_paint",
          pointerId: gesture.pointerId,
          lastImgX: gesture.lastImgX + ux * lastD,
          lastImgY: gesture.lastImgY + uy * lastD,
          erase,
        };
      }
      requestDraw();
      return;
    }
    if (gesture.kind === "pan") {
      const movedX = e.clientX - gesture.startX;
      const movedY = e.clientY - gesture.startY;
      const didCrossThreshold = Math.hypot(movedX, movedY) >= ARTBOARD_DRAG_THRESHOLD;
      if (gesture.tapArtboardId && !gesture.moved && !didCrossThreshold) {
        return;
      }
      const dx = e.clientX - gesture.x;
      const dy = e.clientY - gesture.y;
      image.panViewport(dx, dy, false);
      requestDraw();
      gesture = {
        kind: "pan",
        x: e.clientX,
        y: e.clientY,
        startX: gesture.startX,
        startY: gesture.startY,
        moved: gesture.moved || didCrossThreshold,
        tapArtboardId: gesture.tapArtboardId,
      };
      return;
    }
    if (gesture.kind === "artboard") {
      if (!gesture.draggable) {
        return;
      }
      const movedX = e.clientX - gesture.startX;
      const movedY = e.clientY - gesture.startY;
      const didCrossThreshold = Math.hypot(movedX, movedY) >= ARTBOARD_DRAG_THRESHOLD;
      if (!gesture.moved && !didCrossThreshold) {
        return;
      }
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale <= 0) return;
      const deltaX = (e.clientX - gesture.x) / t.scale;
      const deltaY = (e.clientY - gesture.y) / t.scale;
      moveArtboardBy(gesture.artboardId, deltaX, deltaY);
      if (gesture.artboardId === state.selectedArtboardId) {
        image.offsetViewportCenter(-deltaX, -deltaY);
      }
      requestDraw();
      gesture = {
        kind: "artboard",
        pointerId: gesture.pointerId,
        artboardId: gesture.artboardId,
        draggable: gesture.draggable,
        moved: true,
        startX: gesture.startX,
        startY: gesture.startY,
        x: e.clientX,
        y: e.clientY,
      };
      return;
    }
    if (gesture.kind === "pinch") {
      if (activePointers.size >= 2) {
        const [p1, p2] = [...activePointers.values()];
        const newDist = Math.hypot(p2.x - p1.x, p2.y - p1.y);
        const newMidX = (p1.x + p2.x) / 2;
        const newMidY = (p1.y + p2.y) / 2;
        const rect = stageRef.getBoundingClientRect();
        const delta = -Math.log(newDist / gesture.dist) / 0.0005;
        image.zoomViewport(delta, true, newMidX - rect.left, newMidY - rect.top);
        image.panViewport(newMidX - gesture.midX, newMidY - gesture.midY, false);
        gesture = { kind: "pinch", dist: newDist, midX: newMidX, midY: newMidY };
        requestDraw();
      }
      return;
    }
    if (gesture.kind === "text_move") {
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale <= 0) return;
      const rect = stageRef.getBoundingClientRect();
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      const world = screenToWorld(sx, sy, t);
      const imgX = world.x - getViewWorldOffset().x;
      const imgY = world.y - getViewWorldOffset().y;
      const rawDx = imgX - gesture.startImgX;
      const rawDy = imgY - gesture.startImgY;
      const bounds = e.metaKey
        ? null
        : textLayerCanvasBounds(gesture.layerIdx, { dx: rawDx, dy: rawDy });
      const snap =
        !e.metaKey && bounds
          ? snapCanvasRectToGuides(bounds, gesture.layerIdx)
          : { dx: 0, dy: 0, guides: [] };
      activeSnapGuides = snap.guides;
      setDraftTextOffset({
        layerIdx: gesture.layerIdx,
        dx: rawDx + snap.dx,
        dy: rawDy + snap.dy,
      });
      requestDraw();
      return;
    }
    if (gesture.kind === "text_rotate") {
      const rect = stageRef.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      const angle = Math.atan2(my - gesture.centerY, mx - gesture.centerX);
      let rotation = gesture.origin.rotation + (angle - gesture.startAngle);
      if (e.shiftKey) {
        rotation =
          Math.round(rotation / CROP_ROTATION_SNAP_STEP) * CROP_ROTATION_SNAP_STEP;
      }
      setDraftTextTransform({
        layerIdx: gesture.layerIdx,
        transform: { ...gesture.origin, rotation },
      });
      requestDraw();
      return;
    }
    if (gesture.kind === "mask") {
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale <= 0) return;
      const dx = (e.clientX - gesture.startX) / t.scale;
      const dy = (e.clientY - gesture.startY) / t.scale;
      const p = gesture.params;
      let next: MaskParamsInfo;
      if (p.kind === "linear") {
        const sx = p.x1 ?? 0,
          sy = p.y1 ?? 0,
          ex = p.x2 ?? 0,
          ey = p.y2 ?? 0;
        if (gesture.handle === "start") {
          next = { ...p, x1: sx + dx, y1: sy + dy };
        } else {
          next = { ...p, x2: ex + dx, y2: ey + dy };
        }
      } else {
        const cx = p.cx ?? 0,
          cy = p.cy ?? 0,
          r = p.radius ?? 0;
        if (gesture.handle === "center") {
          next = { ...p, cx: cx + dx, cy: cy + dy };
        } else {
          const newEdgeX = cx + r + dx;
          const newEdgeY = cy + dy;
          const newR = Math.max(1, Math.hypot(newEdgeX - cx, newEdgeY - cy));
          next = { ...p, radius: newR };
        }
      }
      setDraftMask(next);
      requestDraw();
      return;
    }
    if (gesture.kind === "frame_resize") {
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale <= 0) return;
      const rect = stageRef.getBoundingClientRect();
      const deltaX = (e.clientX - rect.left - gesture.startX) / t.scale;
      const deltaY = (e.clientY - rect.top - gesture.startY) / t.scale;
      const ratio = resolveCropAspectRatio(
        cropAspectRatioPreset(),
        state.canvasWidth,
        state.canvasHeight,
      );
      const next = dragFrameHandle(
        gesture.startFrame,
        gesture.handle,
        deltaX,
        deltaY,
        ratio,
      );
      useFrame().updateDraft(next);
      requestDraw();
      return;
    }
    if (gesture.kind === "image_move") {
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale <= 0) return;
      const rect = stageRef.getBoundingClientRect();
      const dx = (e.clientX - rect.left - gesture.startX) / t.scale;
      const dy = (e.clientY - rect.top - gesture.startY) / t.scale;
      const transform = {
        ...gesture.origin,
        tx: gesture.origin.tx + dx,
        ty: gesture.origin.ty + dy,
      };
      const bounds = e.metaKey ? null : imageLayerCanvasBounds(gesture.layerIdx, transform);
      const snap =
        !e.metaKey && bounds
          ? snapCanvasRectToGuides(bounds, gesture.layerIdx)
          : { dx: 0, dy: 0, guides: [] };
      const snappedTransform = {
        ...transform,
        tx: transform.tx + snap.dx,
        ty: transform.ty + snap.dy,
      };
      activeSnapGuides = snap.guides;
      setDraftImageTransform({
        layerIdx: gesture.layerIdx,
        transform: snappedTransform,
      });
      scheduleImageTransformPreview(gesture.layerIdx, snappedTransform);
      requestDraw();
      return;
    }
    if (gesture.kind === "image_resize") {
      const rect = stageRef.getBoundingClientRect();
      const transform = imageResizeTransformFromPointer(
        gesture.handle,
        gesture.origin,
        e.clientX - rect.left,
        e.clientY - rect.top,
        e.shiftKey,
      );
      if (!transform) return;
      setDraftImageTransform({ layerIdx: gesture.layerIdx, transform });
      scheduleImageTransformPreview(gesture.layerIdx, transform);
      requestDraw();
      return;
    }
    if (gesture.kind === "image_rotate") {
      const rect = stageRef.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      const angle = Math.atan2(my - gesture.centerY, mx - gesture.centerX);
      let rotation = gesture.origin.rotation + (angle - gesture.startAngle);
      if (e.shiftKey) {
        rotation =
          Math.round(rotation / CROP_ROTATION_SNAP_STEP) * CROP_ROTATION_SNAP_STEP;
      }
      const transform = { ...gesture.origin, rotation };
      setDraftImageTransform({ layerIdx: gesture.layerIdx, transform });
      scheduleImageTransformPreview(gesture.layerIdx, transform);
      requestDraw();
      return;
    }
  };

  const onPointerUp = async (e?: PointerEvent) => {
    if (e) {
      activePointers.delete(e.pointerId);
    }
    if (gesture?.kind === "artboard") {
      const shouldSelect =
        !gesture.moved && gesture.artboardId !== state.selectedArtboardId;
      const artboardId = gesture.artboardId;
      const artboardPointerId = gesture.pointerId;
      const movedSelected = gesture.moved && artboardId === state.selectedArtboardId;
      gesture = null;
      if (movedSelected) {
        void image.refreshFinalPreview();
      }
      if (shouldSelect) {
        requestArtboardSelection(artboardId);
      }
      if (stageRef && e && stageRef.hasPointerCapture(artboardPointerId)) {
        stageRef.releasePointerCapture(artboardPointerId);
      }
      return;
    }
    activeSnapGuides = [];
    if (gesture?.kind === "text_move") {
      const g = gesture;
      const draft = draftTextOffset();
      gesture = null;
      setDraftTextOffset(null);
      if (stageRef && e && stageRef.hasPointerCapture(g.pointerId)) {
        stageRef.releasePointerCapture(g.pointerId);
      }
      // Commit only when the layer actually moved; an idle click should still
      // count as a select-only operation.
      if (draft && (draft.dx !== 0 || draft.dy !== 0)) {
        const layer = state.layers[g.layerIdx];
        const tr = layer?.text?.transform;
        if (tr) {
          void layers.setTextTransform(state.layers[g.layerIdx].id, {
            tx: g.originTx + draft.dx,
            ty: g.originTy + draft.dy,
            scale_x: tr.scale_x,
            scale_y: tr.scale_y,
            rotation: tr.rotation,
          });
        }
      }
      requestDraw();
      return;
    }
    if (gesture?.kind === "text_rotate") {
      const g = gesture;
      const draft = draftTextTransform();
      gesture = null;
      if (stageRef && e && stageRef.hasPointerCapture(g.pointerId)) {
        stageRef.releasePointerCapture(g.pointerId);
      }
      setDraftTextTransform(null);
      if (draft && draft.layerIdx === g.layerIdx) {
        void layers.setTextTransform(state.layers[g.layerIdx].id, draft.transform);
      }
      requestDraw();
      return;
    }
    if (gesture?.kind === "brush_paint") {
      if (stageRef && e && stageRef.hasPointerCapture(e.pointerId)) {
        stageRef.releasePointerCapture(e.pointerId);
      }
      gesture = null;
      void finishBrushStroke().catch(handleViewportArtboardActionError);
      return;
    }
    if (
      (gesture?.kind === "frame_resize" ||
        gesture?.kind === "image_move" ||
        gesture?.kind === "image_resize" ||
        gesture?.kind === "image_rotate" ||
        gesture?.kind === "mask") &&
      stageRef &&
      e &&
      stageRef.hasPointerCapture(e.pointerId)
    ) {
      stageRef.releasePointerCapture(e.pointerId);
    }
    if (gesture?.kind === "frame_resize") {
      gesture = null;
      await layers.setFrame(getDraftFrame());
      useFrame().cancelDraft();
      requestDraw();
      return;
    }
    if (
      gesture?.kind === "image_move" ||
      gesture?.kind === "image_resize" ||
      gesture?.kind === "image_rotate"
    ) {
      const g = gesture;
      const draft = draftImageTransform();
      gesture = null;
      if (draft && draft.layerIdx === g.layerIdx) {
        await finishImageTransformPreview();
        // Commit the final transform, then clear the draft so the overlay keeps
        // tracking the dragged value until the committed transform has landed in
        // the store (avoids a one-frame snap-back).
        await layers.setImageTransform(state.layers[g.layerIdx].id, draft.transform);
      }
      setDraftImageTransform(null);
      requestDraw();
      return;
    }
    if (gesture?.kind === "mask") {
      const mp = draftMask();
      if (mp) {
        const layer = state.selectedLayerId!;
        if (mp.kind === "linear") {
          void layers.applyGradientMask({
            kind: "linear",
            layer,
            x1: mp.x1 ?? 0,
            y1: mp.y1 ?? 0,
            x2: mp.x2 ?? 0,
            y2: mp.y2 ?? 0,
          });
        } else {
          void layers.applyGradientMask({
            kind: "radial",
            layer,
            cx: mp.cx ?? 0,
            cy: mp.cy ?? 0,
            radius: mp.radius ?? 0,
          });
        }
        setDraftMask(null);
      }
      gesture = null;
      return;
    }
    if (gesture?.kind === "pinch") {
      void image.refreshFinalPreview();
      if (activePointers.size === 1) {
        const [p] = [...activePointers.values()];
        gesture = {
          kind: "pan",
          x: p.x,
          y: p.y,
          startX: p.x,
          startY: p.y,
          moved: true,
          tapArtboardId: null,
        };
      } else {
        gesture = null;
      }
      return;
    }
    if (gesture?.kind === "pan") {
      const tappedArtboardId = !gesture.moved ? gesture.tapArtboardId : null;
      void image.refreshFinalPreview();
      gesture = null;
      if (tappedArtboardId && tappedArtboardId !== state.selectedArtboardId) {
        requestArtboardSelection(tappedArtboardId);
      }
      return;
    }
    gesture = null;
  };

  createEffect(() => {
    image.previewTile();
    image.backdropTile();
    state.selectedArtboardId;
    state.selectedLayerIdx;
    state.selectedLayerPart;
    if (lastStagePointer) {
      updateViewportToneFromPointer(lastStagePointer.x, lastStagePointer.y);
      return;
    }
    setToneTarget(null);
  });

  return (
    <section class="relative flex min-h-0 flex-1 overflow-hidden touch-compact:min-h-[42vh]">
      <div
        ref={stageRef}
        class="relative flex-1 overflow-hidden"
        style={{ "touch-action": "none", cursor: viewportCursorStyle() }}
        onContextMenu={(e) => e.preventDefault()}
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onDblClick={onDoubleClick}
        onPointerLeave={(e) => {
          lastStagePointer = null;
          setToneTarget(null);
          onPointerUp(e);
        }}
        onPointerCancel={(e) => {
          lastStagePointer = null;
          setToneTarget(null);
          onPointerUp(e);
        }}
      >
        <div
          ref={setContainerRef}
          class="relative flex h-full w-full items-center justify-center lg:h-full"
        >
          <canvas
            ref={canvasRef}
            width="800"
            height="600"
            style={{
              width: "100%",
              height: "100%",
            }}
            class={`${
              state.artboards.length === 0 && !state.isLoading
                ? "opacity-0"
                : "opacity-100"
            }`}
          />

          <Show when={editingTextLayerIdx() !== null && textEditorStyle()}>
            <textarea
              ref={textEditorRef}
              class="absolute z-30 m-0 resize-none overflow-hidden border-0 bg-transparent p-0 outline outline-1 outline-offset-2 outline-sky-400/80"
              style={textEditorStyle() ?? undefined}
              value={editingTextContent()}
              spellcheck={false}
              wrap={
                state.layers[editingTextLayerIdx() ?? -1]?.text?.style.max_width === null
                  ? "off"
                  : "soft"
              }
              onInput={(event) => {
                const idx = editingTextLayerIdx();
                if (idx === null) return;
                setDraftTextContent({
                  layerIdx: idx,
                  content: event.currentTarget.value,
                });
                void layers.updateTextContent(state.layers[idx].id, event.currentTarget.value);
              }}
              onBlur={() =>
                void finishTextEditing().catch(handleViewportArtboardActionError)
              }
              onPointerDown={(event) => event.stopPropagation()}
              onPointerMove={(event) => event.stopPropagation()}
              onPointerUp={(event) => event.stopPropagation()}
              onDblClick={(event) => event.stopPropagation()}
              onWheel={(event) => event.stopPropagation()}
              onKeyDown={(event) => {
                event.stopPropagation();
                if (event.key === "Escape") {
                  event.preventDefault();
                  void finishTextEditing({ focusStage: true }).catch(
                    handleViewportArtboardActionError,
                  );
                }
              }}
            />
          </Show>

          <Show when={previewDebugMap()} keyed>
            {(debug) => (
              <div class="pointer-events-none absolute right-4 top-4 w-[220px] rounded-md border border-white/15 bg-black/70 p-4xs type-caption font-mono leading-4 text-white/75 shadow-lg backdrop-blur">
                <svg
                  width={debug.mapWidth}
                  height={debug.mapHeight}
                  viewBox={`0 0 ${debug.mapWidth} ${debug.mapHeight}`}
                  class="block rounded-4xs bg-black/45"
                >
                  <rect
                    x={debug.canvas.x}
                    y={debug.canvas.y}
                    width={debug.canvas.width}
                    height={debug.canvas.height}
                    fill="rgba(255,255,255,0.06)"
                    stroke="rgba(255,255,255,0.45)"
                    stroke-width="1"
                  />
                  <Show when={debug.backdrop}>
                    {(rect) => (
                      <rect
                        x={rect().x}
                        y={rect().y}
                        width={rect().width}
                        height={rect().height}
                        fill="rgba(56,189,248,0.10)"
                        stroke="rgba(56,189,248,0.95)"
                        stroke-width="1.5"
                      />
                    )}
                  </Show>
                  <Show when={debug.preview}>
                    {(rect) => (
                      <rect
                        x={rect().x}
                        y={rect().y}
                        width={rect().width}
                        height={rect().height}
                        fill="rgba(34,197,94,0.14)"
                        stroke="rgba(34,197,94,0.95)"
                        stroke-width="1.5"
                      />
                    )}
                  </Show>
                  <Show when={debug.visible}>
                    {(rect) => (
                      <rect
                        x={rect().x}
                        y={rect().y}
                        width={rect().width}
                        height={rect().height}
                        fill="none"
                        stroke="rgba(250,204,21,0.98)"
                        stroke-width="2"
                        stroke-dasharray="4 3"
                      />
                    )}
                  </Show>
                </svg>
                <div class="mt-4xs grid grid-cols-[auto_minmax(0,1fr)] gap-x-4xs">
                  <span class="text-yellow-300">view</span>
                  <span class="truncate">{debug.visibleLabel}</span>
                  <span class="text-green-300">prev</span>
                  <span class="truncate">{debug.previewLabel}</span>
                  <span class="text-sky-300">back</span>
                  <span class="truncate">{debug.backdropLabel}</span>
                  <span class="text-white/45">zoom</span>
                  <span>{state.viewportZoom.toFixed(3)}</span>
                </div>
              </div>
            )}
          </Show>

          {whiteBalancePickerLayerId() !== null && (
            <div class="pointer-events-none absolute left-4 top-4 rounded-full border border-white/10 bg-black/50 px-3xs py-1.5 type-control-super-wide text-white/75 backdrop-blur">
              Pick neutral
            </div>
          )}
          {(activeMask() || brushPaintingActive()) && (
            <div class="absolute left-4 top-4 flex items-center gap-4xs rounded-full border border-white/10 bg-black/50 px-3xs py-5xs type-control-super-wide text-white/75 backdrop-blur">
              <span>Mask</span>
              {brushPaintingActive() ? (
                <span class="text-white/35">Brush</span>
              ) : (
                <div class="flex items-center gap-5xs">
                  <Button
                    type="button"
                    class={maskKindButtonClass("linear")}
                    aria-pressed={activeMask()?.kind === "linear"}
                    onClick={() => void setGradientMaskKind("linear")}
                  >
                    Linear
                  </Button>
                  <Button
                    type="button"
                    class={maskKindButtonClass("radial")}
                    aria-pressed={activeMask()?.kind === "radial"}
                    onClick={() => void setGradientMaskKind("radial")}
                  >
                    Radial
                  </Button>
                </div>
              )}
              <div class="flex items-center gap-2xs">
                {brushPaintingActive() && (
                  <>
                    <div class="h-3.5 w-px bg-white/20" />
                    <Slider
                      label="Size"
                      value={brushSize()}
                      defaultValue={100}
                      min={5}
                      max={500}
                      step={1}
                      valueLabel={`${brushSize()}px`}
                      onChange={setBrushSize}
                      containerClass="flex items-center gap-1.5"
                      sliderClass="w-[150px]!"
                      tooltip
                    />
                    <div class="h-3.5 w-px bg-white/20" />
                    <Slider
                      label="Softness"
                      value={brushSoftness()}
                      defaultValue={0.5}
                      min={0}
                      max={1}
                      step={0.01}
                      valueLabel={`${Math.round(brushSoftness() * 100)}%`}
                      onChange={setBrushSoftness}
                      containerClass="flex items-center gap-1.5"
                      sliderClass="w-[150px]!"
                      tooltip
                    />
                  </>
                )}
              </div>
            </div>
          )}
          {shouldShowZoomIndicator() && viewportZoomPercent() !== null && (
            <Button
              type="button"
              class={`absolute ${zoomIndicatorPositionClass()} flex items-center gap-4xs rounded-full border border-white/10 bg-black/50 px-3xs py-4xs type-control-super-wide text-white/75 backdrop-blur transition hover:border-white/20 hover:bg-black/60`}
              onClick={() => image.resetViewport()}
            >
              <span>Zoom</span>
              <span class="text-white/35">{viewportZoomPercent()}%</span>
            </Button>
          )}
          <div
            class="absolute bottom-4 left-1/2 z-20 hidden -translate-x-1/2 items-center gap-5xs rounded-lg border border-white/10 bg-black/55 p-5xs shadow-lg backdrop-blur md:flex touch-compact:hidden"
            onPointerDown={(event) => event.stopPropagation()}
            onPointerMove={(event) => event.stopPropagation()}
            onPointerUp={(event) => event.stopPropagation()}
            onDblClick={(event) => event.stopPropagation()}
            onWheel={(event) => event.stopPropagation()}
          >
            <Button
              type="button"
              class={viewportToolButtonClass("select")}
              aria-label="Select tool"
              aria-pressed={viewportTool() === "select"}
              title="Select"
              onClick={() => selectViewportTool("select")}
            >
              <svg
                viewBox="0 0 24 24"
                class="h-4.5 w-4.5"
                fill="none"
                stroke="currentColor"
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="1.8"
                aria-hidden="true"
              >
                <path d="M5 3l8.5 17 1.7-6.2L21 11.5 5 3z" />
              </svg>
            </Button>
            <Button
              type="button"
              class={viewportToolButtonClass("text")}
              aria-label="Text tool"
              aria-pressed={viewportTool() === "text"}
              title="Text: click to add, click existing text to edit"
              onClick={() => selectViewportTool("text")}
            >
              <svg
                viewBox="0 0 24 24"
                class="h-4.5 w-4.5"
                fill="none"
                stroke="currentColor"
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="1.8"
                aria-hidden="true"
              >
                <path d="M5 6h14" />
                <path d="M12 6v12" />
                <path d="M9 18h6" />
              </svg>
            </Button>
            <Button
              type="button"
              class={viewportToolButtonClass("mask_brush")}
              aria-label="Mask brush tool"
              aria-pressed={viewportTool() === "mask_brush"}
              title="Mask brush: paint a mask on the selected layer, Alt to erase"
              onClick={() => activateMaskBrushTool()}
            >
              <svg
                viewBox="0 0 24 24"
                class="h-4.5 w-4.5"
                fill="none"
                stroke="currentColor"
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="1.8"
                aria-hidden="true"
              >
                <path d="m9.06 11.9 8.07-8.06a2.85 2.85 0 1 1 4.03 4.03l-8.06 8.08" />
                <path d="M7.07 14.94c-1.66 0-3 1.35-3 3.02 0 1.33-2.5 1.52-2 2.02 1.08 1.1 2.49 2.02 4 2.02 2.2 0 4-1.8 4-4.04a3.01 3.01 0 0 0-3-3.02z" />
              </svg>
            </Button>
            <Button
              type="button"
              class={viewportToolButtonClass("gradient_mask")}
              aria-label="Gradient mask tool"
              aria-pressed={viewportTool() === "gradient_mask"}
              title="Gradient mask: add a linear or radial mask to the selected layer"
              onClick={() => void activateGradientMaskTool()}
            >
              <svg
                viewBox="0 0 24 24"
                class="h-4.5 w-4.5"
                fill="none"
                stroke="currentColor"
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="1.8"
                aria-hidden="true"
              >
                <circle cx="12" cy="12" r="9" />
                <path d="M12 3a9 9 0 0 0 0 18Z" fill="currentColor" stroke="none" />
              </svg>
            </Button>
          </div>
          <Show when={rating.ratingId() !== null && !ratingInArtboardBar()}>
            <MediaRating
              rating={rating.rating()}
              pending={rating.saving()}
              onChange={(next) => void rating.setRating(next)}
              class="absolute left-1/2 top-4 -translate-x-1/2"
            />
          </Show>
        </div>
      </div>
    </section>
  );
};
