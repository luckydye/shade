import type { FrameRect } from "./editor-store";

export type CropAspectRatioPreset =
  | "free"
  | "original"
  | "1:1"
  | "2.35"
  | "2:1"
  | "1:2"
  | "4:5"
  | "5:4"
  | "3:2"
  | "2:3"
  | "16:9"
  | "9:16";

export type FrameResizeHandle =
  | "top-left"
  | "top"
  | "top-right"
  | "right"
  | "bottom-right"
  | "bottom"
  | "bottom-left"
  | "left";

export const CROP_ASPECT_RATIO_OPTIONS: readonly {
  value: CropAspectRatioPreset;
  label: string;
}[] = [
  { value: "free", label: "Free" },
  { value: "original", label: "Original" },
  { value: "1:1", label: "1:1" },
  { value: "2.35", label: "2.35" },
  { value: "2:1", label: "2:1" },
  { value: "1:2", label: "1:2" },
  { value: "4:5", label: "4:5" },
  { value: "5:4", label: "5:4" },
  { value: "3:2", label: "3:2" },
  { value: "2:3", label: "2:3" },
  { value: "16:9", label: "16:9" },
  { value: "9:16", label: "9:16" },
] as const;

export function resolveCropAspectRatio(
  preset: CropAspectRatioPreset,
  canvasWidth: number,
  canvasHeight: number,
) {
  switch (preset) {
    case "free":
      return null;
    case "original":
      if (canvasWidth <= 0 || canvasHeight <= 0) {
        return null;
      }
      return canvasWidth / canvasHeight;
    case "1:1":
      return 1;
    case "2.35":
      return 2.35;
    case "2:1":
      return 2;
    case "1:2":
      return 1 / 2;
    case "4:5":
      return 4 / 5;
    case "5:4":
      return 5 / 4;
    case "3:2":
      return 3 / 2;
    case "2:3":
      return 2 / 3;
    case "16:9":
      return 16 / 9;
    case "9:16":
      return 9 / 16;
    default:
      throw new Error(`unsupported crop aspect ratio preset: ${preset satisfies never}`);
  }
}

function frameFromEdges(
  left: number,
  top: number,
  right: number,
  bottom: number,
): FrameRect {
  return {
    x: Math.round(left),
    y: Math.round(top),
    width: Math.max(1, Math.round(right - left)),
    height: Math.max(1, Math.round(bottom - top)),
  };
}

const movesLeftEdge = (h: FrameResizeHandle) =>
  h === "top-left" || h === "left" || h === "bottom-left";
const movesRightEdge = (h: FrameResizeHandle) =>
  h === "top-right" || h === "right" || h === "bottom-right";
const movesTopEdge = (h: FrameResizeHandle) =>
  h === "top-left" || h === "top" || h === "top-right";
const movesBottomEdge = (h: FrameResizeHandle) =>
  h === "bottom-left" || h === "bottom" || h === "bottom-right";

/**
 * Free (unconstrained) resize of an axis-aligned frame by dragging a handle.
 * Deltas are in source-image pixels. The frame may move past the source image
 * bounds (negative origin or extent beyond the canvas) — expansion is allowed,
 * so no clamping to the canvas is performed.
 */
export function resizeFrameFromHandle(
  start: FrameRect,
  handle: FrameResizeHandle,
  deltaX: number,
  deltaY: number,
): FrameRect {
  let left = start.x;
  let top = start.y;
  let right = start.x + start.width;
  let bottom = start.y + start.height;

  if (movesLeftEdge(handle)) left = Math.min(left + deltaX, right - 1);
  if (movesRightEdge(handle)) right = Math.max(right + deltaX, left + 1);
  if (movesTopEdge(handle)) top = Math.min(top + deltaY, bottom - 1);
  if (movesBottomEdge(handle)) bottom = Math.max(bottom + deltaY, top + 1);

  return frameFromEdges(left, top, right, bottom);
}

/**
 * Resize while preserving `ratio` (width / height). The edge or corner opposite
 * the dragged handle stays anchored; edge drags grow symmetrically along the
 * perpendicular axis. Expansion beyond the source image is allowed.
 */
export function constrainFrameToAspectRatio(
  start: FrameRect,
  handle: FrameResizeHandle,
  deltaX: number,
  deltaY: number,
  ratio: number,
): FrameRect {
  if (!(ratio > 0)) {
    throw new Error("frame aspect ratio must be positive");
  }
  const free = resizeFrameFromHandle(start, handle, deltaX, deltaY);

  let width: number;
  let height: number;
  if (handle === "top" || handle === "bottom") {
    height = free.height;
    width = height * ratio;
  } else if (handle === "left" || handle === "right") {
    width = free.width;
    height = width / ratio;
  } else {
    // Corner: drive by whichever dimension changed more, relative to the start.
    const widthChange = Math.abs(free.width - start.width);
    const heightChange = Math.abs(free.height - start.height) * ratio;
    if (widthChange >= heightChange) {
      width = free.width;
      height = width / ratio;
    } else {
      height = free.height;
      width = height * ratio;
    }
  }
  width = Math.max(1, Math.round(width));
  height = Math.max(1, Math.round(height));

  // Anchor the side(s) opposite the dragged handle.
  let x: number;
  if (movesLeftEdge(handle)) {
    x = start.x + start.width - width; // right edge fixed
  } else if (movesRightEdge(handle)) {
    x = start.x; // left edge fixed
  } else {
    x = start.x + start.width * 0.5 - width * 0.5; // centered (top/bottom drag)
  }
  let y: number;
  if (movesTopEdge(handle)) {
    y = start.y + start.height - height; // bottom edge fixed
  } else if (movesBottomEdge(handle)) {
    y = start.y; // top edge fixed
  } else {
    y = start.y + start.height * 0.5 - height * 0.5; // centered (left/right drag)
  }

  return { x: Math.round(x), y: Math.round(y), width, height };
}

/**
 * Resize the frame to match `ratio` while keeping its center fixed. Used by the
 * aspect-ratio preset picker.
 */
export function fitFrameToAspectRatio(frame: FrameRect, ratio: number): FrameRect {
  if (!(ratio > 0)) {
    throw new Error("frame aspect ratio must be positive");
  }
  let width: number;
  let height: number;
  if (frame.width / frame.height >= ratio) {
    height = frame.height;
    width = height * ratio;
  } else {
    width = frame.width;
    height = width / ratio;
  }
  width = Math.max(1, Math.round(width));
  height = Math.max(1, Math.round(height));
  const centerX = frame.x + frame.width * 0.5;
  const centerY = frame.y + frame.height * 0.5;
  return {
    x: Math.round(centerX - width * 0.5),
    y: Math.round(centerY - height * 0.5),
    width,
    height,
  };
}
