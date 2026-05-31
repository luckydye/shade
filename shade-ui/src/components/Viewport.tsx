import { makeBrushCursor } from "@shade/viewport/brush-cursor";
import { compositeArtboard } from "@shade/viewport/compositor";
import {
  type Anchor,
  type AnchorLayer,
  createAnchorLayer,
} from "@shade/viewport/overlay-anchor";
import {
  buildTransform,
  screenToWorld,
  type WorldTransform,
  worldToScreen,
} from "@shade/viewport/transform";
import {
  type Component,
  createEffect,
  createMemo,
  createSignal,
  For,
  onCleanup,
  Show,
} from "solid-js";
import { render } from "solid-js/web";
import type { MaskParamsInfo } from "../types";
import { type SampledColor, whiteBalanceCorrectionFromColor } from "../utils/color";
import {
  CROP_ASPECT_RATIO_OPTIONS,
  type CropAspectRatioPreset,
  type CropResizeHandle,
  constrainCropDragToAspectRatio,
  fitCropRectToAspectRatio,
  resizeCropFromHandle,
  resolveCropAspectRatio,
} from "../utils/crop-aspect";
import {
  type ArtboardState,
  clamp,
  cropAspectRatioPreset,
  getCommittedCropRect,
  getSelectedArtboard,
  moveArtboardBy,
  setCropAspectRatioPreset,
  setState,
  setWhiteBalancePickerLayerIdx,
  state,
  whiteBalancePickerLayerIdx,
} from "../utils/editor-store";
import { useBrushOverlay } from "../utils/use-brush-overlay";
import { useLayerStack } from "../utils/use-layer-stack";
import { useArtboardRating, useOpenImage } from "../utils/use-open-image";
import { useToneSmoothing } from "../utils/use-tone-smoothing";
import { Button } from "./Button";
import { MediaRating } from "./MediaRating";
import { Slider } from "./Slider";
import { TextQuickControls } from "./TextQuickControls";

type CropHandle =
  | "move"
  | "top-left"
  | "top"
  | "top-right"
  | "right"
  | "bottom-right"
  | "bottom"
  | "bottom-left"
  | "left"
  | "rotate";

type MaskHandle = "start" | "end" | "center" | "edge";

type PressedArtboardChrome =
  | { kind: "title"; artboardId: string }
  | { kind: "close"; artboardId: string }
  | null;

type CropRectWithRotation = {
  x: number;
  y: number;
  width: number;
  height: number;
  rotation: number;
};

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
      kind: "crop";
      pointerId: number;
      handle: CropHandle;
      startX: number;
      startY: number;
      crop: CropRectWithRotation;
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

export function getCropEditTransform(
  cssWidth: number,
  cssHeight: number,
): WorldTransform {
  const offset = getViewWorldOffset();
  return buildTransform(
    {
      centerX: state.viewportCenterX + offset.x,
      centerY: state.viewportCenterY + offset.y,
      zoom: state.viewportZoom,
    },
    { width: cssWidth, height: cssHeight },
    {
      x: offset.x,
      y: offset.y,
      width: state.canvasWidth,
      height: state.canvasHeight,
    },
  );
}

const HANDLE_SIZE = 10;
const ARTBOARD_TITLE_HEIGHT = 24;
const ARTBOARD_TITLE_PADDING_X = 10;
const ARTBOARD_TITLE_MAX_WIDTH = 220;
const ARTBOARD_CLOSE_SIZE = 18;
const ARTBOARD_CLOSE_MARGIN = 6;
const ARTBOARD_CHROME_FADE = 0;
const ARTBOARD_DRAG_THRESHOLD = 6;
const CROP_ROTATION_SNAP_STEP = Math.PI / 36;

function rotatePoint(
  x: number,
  y: number,
  centerX: number,
  centerY: number,
  angle: number,
) {
  const deltaX = x - centerX;
  const deltaY = y - centerY;
  const cos = Math.cos(angle);
  const sin = Math.sin(angle);
  return {
    x: centerX + deltaX * cos - deltaY * sin,
    y: centerY + deltaX * sin + deltaY * cos,
  };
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
  const [pressedArtboardChrome, setPressedArtboardChrome] =
    createSignal<PressedArtboardChrome>(null);
  const [draftCrop, setDraftCrop] = createSignal<CropRectWithRotation | null>(null);
  const [draftMask, setDraftMask] = createSignal<MaskParamsInfo | null>(null);
  const [brushSize, setBrushSize] = createSignal(100);
  const [brushSoftness, setBrushSoftness] = createSignal(0.5);
  const brushOverlay = useBrushOverlay(() => activeMask()?.kind === "brush");
  const [loadingArtboardImage, setLoadingArtboardImage] =
    createSignal<HTMLImageElement | null>(null);
  const rating = useArtboardRating(() => getSelectedArtboard());
  const activePointers = new Map<number, { x: number; y: number }>();
  let lastStagePointer: { x: number; y: number } | null = null;
  const setToneTarget = useToneSmoothing();
  let gesture: Gesture | null = null;

  // Floating, in-viewport controls for the selected text layer (size + weight),
  // anchored to the text's bounding box via the @shade/viewport overlay-anchor
  // primitive. Created once the stage container exists; positioned every frame
  // in `syncTextControls`.
  let textControlsLayer: AnchorLayer | null = null;
  let textControlsAnchor: Anchor | null = null;
  let disposeTextControls: (() => void) | null = null;

  // Live drag offset for a text layer (image-pixel deltas). The rasterized
  // glyphs stay where they are until commit on pointer-up; the selection
  // rectangle alone tracks the pointer for smooth feedback without per-frame
  // Rust roundtrips.
  const [draftTextOffset, setDraftTextOffset] = createSignal<{
    layerIdx: number;
    dx: number;
    dy: number;
  } | null>(null);

  const TEXT_HANDLE_PADDING = 4;

  const selectedCropLayer = () => {
    const layer = state.layers[state.selectedLayerIdx];
    return layer?.kind === "crop" && layer.crop ? layer : null;
  };

  const activeCrop = () => draftCrop() ?? selectedCropLayer()?.crop ?? null;
  const selectedCropAspectRatio = () =>
    resolveCropAspectRatio(
      cropAspectRatioPreset(),
      state.canvasWidth,
      state.canvasHeight,
    );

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
  const selectedArtboard = () => getSelectedArtboard();

  async function applyCropAspectRatioPreset(preset: CropAspectRatioPreset) {
    setCropAspectRatioPreset(preset);
    const cropLayer = selectedCropLayer();
    const crop = activeCrop();
    if (!cropLayer || !crop) {
      return;
    }
    const ratio = resolveCropAspectRatio(preset, state.canvasWidth, state.canvasHeight);
    if (!ratio) {
      return;
    }
    const nextCrop = fitCropRectToAspectRatio(
      crop,
      ratio,
      state.canvasWidth,
      state.canvasHeight,
    );
    setDraftCrop(nextCrop);
    await layers.applyEdit({
      layer_idx: state.selectedLayerIdx,
      op: "crop",
      crop_x: nextCrop.x,
      crop_y: nextCrop.y,
      crop_width: nextCrop.width,
      crop_height: nextCrop.height,
      crop_rotation: nextCrop.rotation,
    });
  }

  const brushCursorStyle = createMemo((): string | undefined => {
    if (activeMask()?.kind !== "brush") return undefined;
    const sw = state.viewportScreenWidth;
    const sh = state.viewportScreenHeight;
    const cw = state.canvasWidth;
    const ch = state.canvasHeight;
    if (sw <= 0 || sh <= 0 || cw <= 0 || ch <= 0) return "none";
    const fitScale = Math.min(sw / cw, sh / ch) * state.viewportZoom;
    return makeBrushCursor(brushSize(), fitScale);
  });
  const viewportCursorStyle = createMemo(() =>
    whiteBalancePickerLayerIdx() !== null ? "crosshair" : brushCursorStyle(),
  );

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

  function requestArtboardSelection(artboardId: string) {
    void image.selectArtboard(artboardId).catch(handleViewportArtboardActionError);
  }

  function requestArtboardClose(artboardId: string) {
    void image.closeArtboard(artboardId).catch(handleViewportArtboardActionError);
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
    let sampleX = cssX;
    let sampleY = cssY;
    const cropLayer = selectedCropLayer();
    const committedCrop = cropLayer ? null : getCommittedCropRect();
    if (committedCrop && committedCrop.rotation !== 0) {
      const cropCenter = worldToScreen(
        toWorldX(committedCrop.x + committedCrop.width * 0.5),
        toWorldY(committedCrop.y + committedCrop.height * 0.5),
        transform,
      );
      const unrotated = rotatePoint(
        sampleX,
        sampleY,
        cropCenter.x,
        cropCenter.y,
        committedCrop.rotation,
      );
      sampleX = unrotated.x;
      sampleY = unrotated.y;
    }
    const world = screenToWorld(sampleX, sampleY, transform);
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
    if (
      committedCrop &&
      (localX < committedCrop.x ||
        localY < committedCrop.y ||
        localX >= committedCrop.x + committedCrop.width ||
        localY >= committedCrop.y + committedCrop.height)
    ) {
      return null;
    }
    const visiblePreview = cropLayer
      ? null
      : (image.previewTile() ?? artboard.previewTile);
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
    const layerIdx = whiteBalancePickerLayerIdx();
    if (layerIdx === null) {
      return false;
    }
    const layer = state.layers[layerIdx];
    if (layer?.kind !== "adjustment") {
      setWhiteBalancePickerLayerIdx(null);
      return true;
    }
    const sample = sampleViewportColorFromPointer(clientX, clientY);
    if (!sample) {
      return true;
    }
    const current = {
      saturation: layer.adjustments?.color?.saturation ?? 1,
      vibrancy: layer.adjustments?.color?.vibrancy ?? 0,
      temperature: layer.adjustments?.color?.temperature ?? 0,
      tint: layer.adjustments?.color?.tint ?? 0,
    };
    const correction = whiteBalanceCorrectionFromColor(sample);
    void layers.applyEdit({
      layer_idx: layerIdx,
      op: "color",
      saturation: current.saturation,
      vibrancy: current.vibrancy,
      temperature: clamp(current.temperature + correction.temperature, -1, 1),
      tint: clamp(current.tint + correction.tint, -1, 1),
    });
    setWhiteBalancePickerLayerIdx(null);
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
    const mp = activeMask();
    if (!mp) return;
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

    if (mp.kind === "brush") {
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

  function cropHandleAtPoint(x: number, y: number) {
    if (!stageRef || !selectedCropLayer()) return null;
    const t = getCropEditTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) return null;
    const draft = activeCrop();
    if (!draft) return null;
    const center = worldToScreen(
      toWorldX(draft.x + draft.width * 0.5),
      toWorldY(draft.y + draft.height * 0.5),
      t,
    );
    const cx = center.x;
    const cy = center.y;
    const cos = Math.cos(-draft.rotation);
    const sin = Math.sin(-draft.rotation);
    const dx = x - cx;
    const dy = y - cy;
    const lx = dx * cos - dy * sin + cx;
    const ly = dx * sin + dy * cos + cy;
    // Rotation handle: 30px above top-center in screen space
    const rotHandleScreenY = cy - draft.height * 0.5 * t.scale - 30;
    const rhDx = 0;
    const rhDy = rotHandleScreenY - cy;
    const rhScreenX =
      cx + rhDx * Math.cos(draft.rotation) - rhDy * Math.sin(draft.rotation);
    const rhScreenY =
      cy + rhDx * Math.sin(draft.rotation) + rhDy * Math.cos(draft.rotation);
    if (Math.hypot(x - rhScreenX, y - rhScreenY) <= HANDLE_SIZE + 4)
      return "rotate" as CropHandle;
    const { x: left, y: top } = worldToScreen(toWorldX(draft.x), toWorldY(draft.y), t);
    const { x: right, y: bottom } = worldToScreen(
      toWorldX(draft.x + draft.width),
      toWorldY(draft.y + draft.height),
      t,
    );
    const nearLeft = Math.abs(lx - left) <= HANDLE_SIZE;
    const nearRight = Math.abs(lx - right) <= HANDLE_SIZE;
    const nearTop = Math.abs(ly - top) <= HANDLE_SIZE;
    const nearBottom = Math.abs(ly - bottom) <= HANDLE_SIZE;
    const inside = lx >= left && lx <= right && ly >= top && ly <= bottom;
    if (nearLeft && nearTop) return "top-left";
    if (nearRight && nearTop) return "top-right";
    if (nearRight && nearBottom) return "bottom-right";
    if (nearLeft && nearBottom) return "bottom-left";
    if (nearTop && inside) return "top";
    if (nearRight && inside) return "right";
    if (nearBottom && inside) return "bottom";
    if (nearLeft && inside) return "left";
    if (inside) return "move";
    return null;
  }

  function drawCropOverlay(
    ctx: CanvasRenderingContext2D,
    cssWidth: number,
    cssHeight: number,
  ) {
    if (!selectedCropLayer()) return;
    const t = getCropEditTransform(cssWidth, cssHeight);
    if (t.scale <= 0) return;
    const draft = activeCrop();
    if (!draft) return;
    const width = draft.width * t.scale;
    const height = draft.height * t.scale;
    const center = worldToScreen(
      toWorldX(draft.x + draft.width * 0.5),
      toWorldY(draft.y + draft.height * 0.5),
      t,
    );
    const cx = center.x;
    const cy = center.y;
    ctx.save();
    // Dimmed overlay with rotated cutout
    ctx.fillStyle = "rgba(0, 0, 0, 0.55)";
    ctx.beginPath();
    ctx.rect(0, 0, cssWidth, cssHeight);
    ctx.save();
    ctx.translate(cx, cy);
    ctx.rotate(draft.rotation);
    ctx.rect(-width / 2, -height / 2, width, height);
    ctx.restore();
    ctx.fill("evenodd");
    // Draw crop rect and grid in rotated space
    ctx.translate(cx, cy);
    ctx.rotate(draft.rotation);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.95)";
    ctx.lineWidth = 1;
    ctx.strokeRect(-width / 2, -height / 2, width, height);
    ctx.strokeStyle = "rgba(255, 255, 255, 0.28)";
    ctx.beginPath();
    ctx.moveTo(-width / 2 + width / 3, -height / 2);
    ctx.lineTo(-width / 2 + width / 3, height / 2);
    ctx.moveTo(-width / 2 + (width * 2) / 3, -height / 2);
    ctx.lineTo(-width / 2 + (width * 2) / 3, height / 2);
    ctx.moveTo(-width / 2, -height / 2 + height / 3);
    ctx.lineTo(width / 2, -height / 2 + height / 3);
    ctx.moveTo(-width / 2, -height / 2 + (height * 2) / 3);
    ctx.lineTo(width / 2, -height / 2 + (height * 2) / 3);
    ctx.stroke();
    // Corner and edge handles
    ctx.fillStyle = "#ffffff";
    for (const [hx, hy] of [
      [-width / 2, -height / 2],
      [0, -height / 2],
      [width / 2, -height / 2],
      [width / 2, 0],
      [width / 2, height / 2],
      [0, height / 2],
      [-width / 2, height / 2],
      [-width / 2, 0],
    ]) {
      ctx.fillRect(hx - 3, hy - 3, 6, 6);
    }
    // Rotation handle: circle above top-center
    ctx.beginPath();
    ctx.arc(0, -height / 2 - 30, 5, 0, Math.PI * 2);
    ctx.fillStyle = "#ffffff";
    ctx.fill();
    ctx.strokeStyle = "rgba(255, 255, 255, 0.5)";
    ctx.beginPath();
    ctx.moveTo(0, -height / 2);
    ctx.lineTo(0, -height / 2 - 25);
    ctx.stroke();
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
   *  selection rectangle tracks the pointer between commit and refresh. */
  function effectiveTextBounds(layerIdx: number) {
    const layer = state.layers[layerIdx];
    if (layer?.kind !== "text" || !layer.text?.bounds) return null;
    const b = layer.text.bounds;
    const draft = draftTextOffset();
    const dx = draft && draft.layerIdx === layerIdx ? draft.dx : 0;
    const dy = draft && draft.layerIdx === layerIdx ? draft.dy : 0;
    return { x: b.x + dx, y: b.y + dy, width: b.width, height: b.height };
  }

  /** Topmost text layer (in render order) whose canvas-pixel bbox contains
   *  the given image-pixel point. Returns the layer index, or `null`. */
  function textLayerAtImagePoint(imgX: number, imgY: number) {
    for (let i = state.layers.length - 1; i >= 0; i--) {
      const layer = state.layers[i];
      if (layer.kind !== "text" || !layer.visible) continue;
      const b = effectiveTextBounds(i);
      if (!b) continue;
      const pad = TEXT_HANDLE_PADDING;
      if (
        imgX >= b.x - pad &&
        imgX <= b.x + b.width + pad &&
        imgY >= b.y - pad &&
        imgY <= b.y + b.height + pad
      ) {
        return i;
      }
    }
    return null;
  }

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
    const b = effectiveTextBounds(idx);
    if (!b) return;
    const t = getViewTransform(cssWidth, cssHeight);
    if (t.scale <= 0) return;
    const topLeft = worldToScreen(toWorldX(b.x), toWorldY(b.y), t);
    const bottomRight = worldToScreen(
      toWorldX(b.x + b.width),
      toWorldY(b.y + b.height),
      t,
    );
    const sx = topLeft.x;
    const sy = topLeft.y;
    const sw = bottomRight.x - topLeft.x;
    const sh = bottomRight.y - topLeft.y;
    ctx.save();
    ctx.strokeStyle = "rgba(96, 165, 250, 0.95)";
    ctx.lineWidth = 1.5;
    ctx.strokeRect(sx, sy, sw, sh);
    ctx.fillStyle = "#60a5fa";
    for (const [hx, hy] of [
      [sx, sy],
      [sx + sw, sy],
      [sx + sw, sy + sh],
      [sx, sy + sh],
    ]) {
      ctx.fillRect(hx - 3, hy - 3, 6, 6);
    }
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
    const offset = getViewWorldOffset();
    anchor.setTarget({
      artboard: { worldX: offset.x, worldY: offset.y, width: 0, height: 0 },
      x: bounds.x,
      y: bounds.y,
      width: bounds.width,
      height: bounds.height,
    });
    anchor.setVisible(true);
    layerLayer.sync(getViewTransform(cssWidth, cssHeight));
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

    const selectedArtboard = getSelectedArtboard();
    if (selectedArtboard) {
      const t = getViewTransform(cssWidth, cssHeight);
      const visibleArtboardIds = state.artboards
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
        const shouldFadeChrome =
          visibleArtboardIds.length === 1 && visibleArtboardIds[0] === artboard.id;
        const cropLayer = isSelected ? selectedCropLayer() : null;
        const committedCrop = isSelected ? getCommittedCropRect() : null;
        const clip = cropLayer || !committedCrop ? undefined : committedCrop;
        const visibleBackdrop = isSelected
          ? (image.backdropTile() ?? artboard.backdropTile)
          : artboard.backdropTile;
        const visiblePreview =
          isSelected && !cropLayer ? (image.previewTile() ?? artboard.previewTile) : null;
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
        ctx.save();
        ctx.globalAlpha = shouldFadeChrome ? ARTBOARD_CHROME_FADE : 1;
        ctx.strokeStyle = "rgba(148, 148, 148, 0.7)";
        ctx.lineWidth = isSelected ? 2 : 1;
        ctx.strokeRect(sx, sy, sw, sh);
        ctx.font = "600 12px ui-monospace, SFMono-Regular, Menlo, monospace";
        const measured = ctx.measureText(artboard.title);
        const labelWidth = Math.min(
          ARTBOARD_TITLE_MAX_WIDTH,
          measured.width + ARTBOARD_TITLE_PADDING_X * 2,
        );
        const labelX = sx;
        const labelY = sy - ARTBOARD_TITLE_HEIGHT - 6;
        const pressedChrome = pressedArtboardChrome();
        const titlePressed =
          pressedChrome?.kind === "title" && pressedChrome.artboardId === artboard.id;
        const closePressed =
          pressedChrome?.kind === "close" && pressedChrome.artboardId === artboard.id;
        ctx.fillStyle = titlePressed
          ? "rgba(214, 214, 214, 0.98)"
          : isSelected
            ? "rgba(255, 255, 255, 0.95)"
            : "rgba(148, 148, 148, 0.78)";
        ctx.fillRect(labelX, labelY, labelWidth, ARTBOARD_TITLE_HEIGHT);
        ctx.fillStyle = titlePressed
          ? "rgba(12, 12, 12, 0.98)"
          : "rgba(32, 32, 32, 0.95)";
        ctx.textBaseline = "middle";
        ctx.fillText(
          artboard.title,
          labelX + ARTBOARD_TITLE_PADDING_X,
          labelY + ARTBOARD_TITLE_HEIGHT * 0.5,
          labelWidth - ARTBOARD_TITLE_PADDING_X * 2,
        );
        const closeX = sx + sw - ARTBOARD_CLOSE_SIZE;
        const closeY = labelY;
        ctx.fillStyle = closePressed
          ? "rgba(214, 214, 214, 0.98)"
          : "rgba(148, 148, 148, 0.82)";
        ctx.fillRect(closeX, closeY, ARTBOARD_CLOSE_SIZE, ARTBOARD_CLOSE_SIZE);
        ctx.strokeStyle = closePressed
          ? "rgba(12, 12, 12, 0.98)"
          : "rgba(32, 32, 32, 0.95)";
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.moveTo(closeX + 5, closeY + 5);
        ctx.lineTo(closeX + ARTBOARD_CLOSE_SIZE - 5, closeY + ARTBOARD_CLOSE_SIZE - 5);
        ctx.moveTo(closeX + ARTBOARD_CLOSE_SIZE - 5, closeY + 5);
        ctx.lineTo(closeX + 5, closeY + ARTBOARD_CLOSE_SIZE - 5);
        ctx.stroke();
        ctx.restore();
      }
    }

    drawCropOverlay(ctx, cssWidth, cssHeight);
    drawMaskOverlay(ctx, cssWidth, cssHeight);
    drawTextOverlay(ctx, cssWidth, cssHeight);
    syncTextControls(cssWidth, cssHeight);
  }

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
    pressedArtboardChrome();
    image.backdropTile();
    image.previewTile();
    loadingArtboardImage();
    draftTextOffset();
    whiteBalancePickerLayerIdx();
    drawFrame();
  });

  // Mount the text controls overlay once the stage container exists. The anchor
  // element is owned by the overlay layer; we render the Solid control into it
  // and let `syncTextControls` position it each frame.
  createEffect(() => {
    const container = containerRef();
    if (!container || textControlsLayer) return;
    const overlay = createAnchorLayer();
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
  });

  onCleanup(() => {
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
    const cropLayer = selectedCropLayer();
    setDraftCrop(cropLayer?.crop ?? null);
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

  function artboardTitleAtPoint(sx: number, sy: number): ArtboardState | null {
    if (!stageRef) return null;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    const scratch = document.createElement("canvas");
    const ctx = scratch.getContext("2d");
    if (!ctx) {
      throw new Error("2d canvas context required for artboard title hit testing");
    }
    ctx.font = "600 12px ui-monospace, SFMono-Regular, Menlo, monospace";
    for (let idx = state.artboards.length - 1; idx >= 0; idx -= 1) {
      const artboard = state.artboards[idx];
      const x = artboard.worldX * t.scale + t.dx;
      const y = artboard.worldY * t.scale + t.dy;
      const width = Math.min(
        ARTBOARD_TITLE_MAX_WIDTH,
        ctx.measureText(artboard.title).width + ARTBOARD_TITLE_PADDING_X * 2,
      );
      const titleY = y - ARTBOARD_TITLE_HEIGHT - 6;
      if (
        sx >= x &&
        sx <= x + width &&
        sy >= titleY &&
        sy <= titleY + ARTBOARD_TITLE_HEIGHT
      ) {
        return artboard;
      }
    }
    return null;
  }

  function artboardCloseAtPoint(sx: number, sy: number): ArtboardState | null {
    if (!stageRef) return null;
    const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
    for (let idx = state.artboards.length - 1; idx >= 0; idx -= 1) {
      const artboard = state.artboards[idx];
      const x =
        artboard.worldX * t.scale + t.dx + artboard.width * t.scale - ARTBOARD_CLOSE_SIZE;
      const y = artboard.worldY * t.scale + t.dy - ARTBOARD_TITLE_HEIGHT - 6;
      if (
        sx >= x &&
        sx <= x + ARTBOARD_CLOSE_SIZE &&
        sy >= y &&
        sy <= y + ARTBOARD_CLOSE_SIZE
      ) {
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
    const rect = stageRef.getBoundingClientRect();
    if (e.button === 0 && whiteBalancePickerLayerIdx() !== null) {
      e.preventDefault();
      lastStagePointer = { x: e.clientX, y: e.clientY };
      updateViewportToneFromPointer(e.clientX, e.clientY);
      if (applyWhiteBalancePick(e.clientX, e.clientY)) {
        return;
      }
    }
    const clickedArtboardClose = artboardCloseAtPoint(
      e.clientX - rect.left,
      e.clientY - rect.top,
    );
    if (e.button === 0 && clickedArtboardClose) {
      setPressedArtboardChrome({
        kind: "close",
        artboardId: clickedArtboardClose.id,
      });
      return;
    }
    const clickedArtboardTitle =
      e.button === 0
        ? artboardTitleAtPoint(e.clientX - rect.left, e.clientY - rect.top)
        : null;
    const clickedArtboard = artboardAtPoint(e.clientX - rect.left, e.clientY - rect.top);
    lastStagePointer = { x: e.clientX, y: e.clientY };
    activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (selectedCropLayer() && e.button === 0) {
      const handle = cropHandleAtPoint(e.clientX - rect.left, e.clientY - rect.top);
      if (!handle) return;
      const crop = activeCrop();
      if (!crop) {
        throw new Error("crop interaction requires a crop layer");
      }
      gesture = {
        kind: "crop",
        pointerId: e.pointerId,
        handle,
        startX: e.clientX,
        startY: e.clientY,
        crop,
      };
      stageRef.setPointerCapture(e.pointerId);
      drawFrame();
      return;
    }
    if (activeMask()?.kind === "brush" && e.button === 0) {
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale > 0) {
        const rect = stageRef.getBoundingClientRect();
        const sx = e.clientX - rect.left;
        const sy = e.clientY - rect.top;
        const world = screenToWorld(sx, sy, t);
        const imgX = world.x - getViewWorldOffset().x;
        const imgY = world.y - getViewWorldOffset().y;
        const erase = e.altKey;
        brushOverlay.stamp(imgX, imgY, brushSize(), brushSoftness(), erase);
        void layers.stampBrushMask(
          state.selectedLayerIdx,
          imgX,
          imgY,
          brushSize(),
          brushSoftness(),
          erase,
        );
        gesture = {
          kind: "brush_paint",
          pointerId: e.pointerId,
          lastImgX: imgX,
          lastImgY: imgY,
          erase,
        };
        stageRef.setPointerCapture(e.pointerId);
        drawFrame();
        return;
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
        drawFrame();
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
    if (clickedArtboardTitle) {
      setPressedArtboardChrome({
        kind: "title",
        artboardId: clickedArtboardTitle.id,
      });
      gesture = {
        kind: "artboard",
        pointerId: e.pointerId,
        artboardId: clickedArtboardTitle.id,
        draggable: true,
        moved: false,
        startX: e.clientX,
        startY: e.clientY,
        x: e.clientX,
        y: e.clientY,
      };
      stageRef.setPointerCapture(e.pointerId);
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
        const world = screenToWorld(sx, sy, tView);
        const imgX = world.x - getViewWorldOffset().x;
        const imgY = world.y - getViewWorldOffset().y;
        const hitIdx = textLayerAtImagePoint(imgX, imgY);
        if (hitIdx !== null) {
          const layer = state.layers[hitIdx];
          const tx = layer.text?.transform.tx ?? 0;
          const ty = layer.text?.transform.ty ?? 0;
          if (state.selectedLayerIdx !== hitIdx) {
            setState("selectedLayerIdx", hitIdx);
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
          drawFrame();
          return;
        }
        const sel = state.layers[state.selectedLayerIdx];
        if (sel?.kind === "text") {
          setState("selectedLayerIdx", -1);
        }
      }
    }
    if (clickedArtboard) {
      setPressedArtboardChrome(null);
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
    setPressedArtboardChrome(null);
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
          void layers.stampBrushMask(
            state.selectedLayerIdx,
            ix,
            iy,
            brushSize(),
            brushSoftness(),
            erase,
          );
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
      drawFrame();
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
      drawFrame();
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
      if (!gesture.moved) {
        setPressedArtboardChrome(null);
      }
      const t = getViewTransform(stageRef.clientWidth, stageRef.clientHeight);
      if (t.scale <= 0) return;
      const deltaX = (e.clientX - gesture.x) / t.scale;
      const deltaY = (e.clientY - gesture.y) / t.scale;
      moveArtboardBy(gesture.artboardId, deltaX, deltaY);
      if (gesture.artboardId === state.selectedArtboardId) {
        image.offsetViewportCenter(-deltaX, -deltaY);
      }
      drawFrame();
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
        drawFrame();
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
      setDraftTextOffset({
        layerIdx: gesture.layerIdx,
        dx: imgX - gesture.startImgX,
        dy: imgY - gesture.startImgY,
      });
      drawFrame();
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
      drawFrame();
      return;
    }
    // Crop handle drag
    const t = getCropEditTransform(stageRef.clientWidth, stageRef.clientHeight);
    if (t.scale <= 0) {
      throw new Error("crop mode requires visible image bounds");
    }
    const start = gesture.crop;
    if (gesture.handle === "rotate") {
      const center = worldToScreen(
        toWorldX(start.x + start.width * 0.5),
        toWorldY(start.y + start.height * 0.5),
        t,
      );
      const rect = stageRef.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      const rawAngle = Math.atan2(mx - center.x, -(my - center.y));
      const angle = e.shiftKey
        ? Math.round(rawAngle / CROP_ROTATION_SNAP_STEP) * CROP_ROTATION_SNAP_STEP
        : rawAngle;
      setDraftCrop({ ...start, rotation: angle });
      drawFrame();
      return;
    }
    const rawDx = (e.clientX - gesture.startX) / t.scale;
    const rawDy = (e.clientY - gesture.startY) / t.scale;
    const cos = Math.cos(-start.rotation);
    const sin = Math.sin(-start.rotation);
    const deltaX = rawDx * cos - rawDy * sin;
    const deltaY = rawDx * sin + rawDy * cos;
    let next = start;
    const aspectRatio = selectedCropAspectRatio();
    if (gesture.handle === "move") {
      next = {
        ...start,
        x: Math.min(Math.max(0, start.x + rawDx), state.canvasWidth - start.width),
        y: Math.min(Math.max(0, start.y + rawDy), state.canvasHeight - start.height),
      };
    } else if (aspectRatio) {
      next = constrainCropDragToAspectRatio(
        start,
        gesture.handle as CropResizeHandle,
        deltaX,
        deltaY,
        aspectRatio,
        state.canvasWidth,
        state.canvasHeight,
      );
    } else {
      next = resizeCropFromHandle(
        start,
        gesture.handle as CropResizeHandle,
        deltaX,
        deltaY,
        state.canvasWidth,
        state.canvasHeight,
      );
    }
    setDraftCrop(next);
    drawFrame();
  };

  const onPointerUp = (e?: PointerEvent) => {
    if (e) {
      activePointers.delete(e.pointerId);
    }
    if (pressedArtboardChrome()?.kind === "close" && e && stageRef) {
      const rect = stageRef.getBoundingClientRect();
      const releasedClose = artboardCloseAtPoint(
        e.clientX - rect.left,
        e.clientY - rect.top,
      );
      const pressedClose = pressedArtboardChrome();
      setPressedArtboardChrome(null);
      if (
        pressedClose?.kind === "close" &&
        releasedClose?.id === pressedClose.artboardId
      ) {
        requestArtboardClose(pressedClose.artboardId);
      }
      return;
    }
    if (gesture?.kind === "artboard") {
      const shouldSelect =
        !gesture.moved && gesture.artboardId !== state.selectedArtboardId;
      const artboardId = gesture.artboardId;
      const artboardPointerId = gesture.pointerId;
      setPressedArtboardChrome(null);
      gesture = null;
      if (shouldSelect) {
        requestArtboardSelection(artboardId);
      }
      if (stageRef && e && stageRef.hasPointerCapture(artboardPointerId)) {
        stageRef.releasePointerCapture(artboardPointerId);
      }
      return;
    }
    setPressedArtboardChrome(null);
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
          void layers.setTextTransform(g.layerIdx, {
            tx: g.originTx + draft.dx,
            ty: g.originTy + draft.dy,
            scale_x: tr.scale_x,
            scale_y: tr.scale_y,
            rotation: tr.rotation,
          });
        }
      }
      drawFrame();
      return;
    }
    if (gesture?.kind === "brush_paint") {
      if (stageRef && e && stageRef.hasPointerCapture(e.pointerId)) {
        stageRef.releasePointerCapture(e.pointerId);
      }
      gesture = null;
      // Refresh GPU preview after stroke is committed
      void image.refreshPreview();
      return;
    }
    if (
      (gesture?.kind === "crop" || gesture?.kind === "mask") &&
      stageRef &&
      e &&
      stageRef.hasPointerCapture(e.pointerId)
    ) {
      stageRef.releasePointerCapture(e.pointerId);
    }
    if (gesture?.kind === "mask") {
      const mp = draftMask();
      if (mp) {
        const idx = state.selectedLayerIdx;
        if (mp.kind === "linear") {
          void layers.applyGradientMask({
            kind: "linear",
            layer_idx: idx,
            x1: mp.x1 ?? 0,
            y1: mp.y1 ?? 0,
            x2: mp.x2 ?? 0,
            y2: mp.y2 ?? 0,
          });
        } else {
          void layers.applyGradientMask({
            kind: "radial",
            layer_idx: idx,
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
    if (gesture?.kind === "crop") {
      const crop = draftCrop();
      if (crop && selectedCropLayer()) {
        void layers.applyEdit({
          layer_idx: state.selectedLayerIdx,
          op: "crop",
          crop_x: crop.x,
          crop_y: crop.y,
          crop_width: crop.width,
          crop_height: crop.height,
          crop_rotation: crop.rotation,
        });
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
            onDblClick={() => image.resetViewport()}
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

          <Show when={previewDebugMap()} keyed>
            {(debug) => (
              <div class="pointer-events-none absolute right-4 top-4 w-[220px] rounded-md border border-white/15 bg-black/70 p-2 font-mono text-[10px] leading-4 text-white/75 shadow-lg backdrop-blur">
                <svg
                  width={debug.mapWidth}
                  height={debug.mapHeight}
                  viewBox={`0 0 ${debug.mapWidth} ${debug.mapHeight}`}
                  class="block rounded bg-black/45"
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
                <div class="mt-2 grid grid-cols-[auto_minmax(0,1fr)] gap-x-2">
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

          {whiteBalancePickerLayerIdx() !== null && (
            <div class="pointer-events-none absolute left-4 top-4 rounded-full border border-white/10 bg-black/50 px-3 py-1.5 text-[11px] font-semibold uppercase tracking-[0.12em] text-white/75 backdrop-blur">
              Pick neutral
            </div>
          )}
          {selectedCropLayer() && activeCrop() && (
            <div class="absolute left-4 top-4 flex items-center gap-2 rounded-full border border-white/10 bg-black/50 px-3 py-2 text-[11px] font-semibold uppercase tracking-[0.12em] text-white/75 backdrop-blur">
              <span>Crop</span>
              <select
                value={cropAspectRatioPreset()}
                onChange={(event) =>
                  void applyCropAspectRatioPreset(
                    event.currentTarget.value as CropAspectRatioPreset,
                  )
                }
                class="pointer-events-auto rounded-full border border-white/10 bg-black/30 px-2 py-1 text-[11px] font-semibold uppercase tracking-[0.12em] text-white/75 outline-none transition-colors hover:border-white/20 focus-visible:border-white/30"
              >
                <For each={CROP_ASPECT_RATIO_OPTIONS}>
                  {(option) => <option value={option.value}>{option.label}</option>}
                </For>
              </select>
            </div>
          )}
          {activeMask() && (
            <div
              class="absolute left-4 top-4 flex items-center gap-2 rounded-full border border-white/10 bg-black/50 px-3 py-1 text-[11px] font-semibold uppercase tracking-[0.12em] text-white/75 backdrop-blur"
              style={{
                "pointer-events": activeMask()?.kind === "brush" ? "auto" : "none",
              }}
            >
              <span>Mask</span>
              <span class="text-white/35">
                {activeMask()?.kind === "linear"
                  ? "Linear"
                  : activeMask()?.kind === "radial"
                    ? "Radial"
                    : "Brush"}
              </span>
              <div class="flex items-center gap-4">
                {activeMask()?.kind === "brush" && (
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
              class={`absolute ${zoomIndicatorPositionClass()} flex items-center gap-2 rounded-full border border-white/10 bg-black/50 px-3 py-2 text-[11px] font-semibold uppercase tracking-[0.12em] text-white/75 backdrop-blur transition hover:border-white/20 hover:bg-black/60`}
              onClick={() => image.resetViewport()}
            >
              <span>Zoom</span>
              <span class="text-white/35">{viewportZoomPercent()}%</span>
            </Button>
          )}
          <Show when={rating.ratingId() !== null}>
            <MediaRating
              rating={rating.rating()}
              pending={rating.saving()}
              onChange={(next) => void rating.setRating(next)}
              class="absolute bottom-4 left-1/2 -translate-x-1/2"
            />
          </Show>
        </div>
      </div>
    </section>
  );
};
