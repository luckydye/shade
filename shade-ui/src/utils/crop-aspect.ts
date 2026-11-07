import { getCoreMath } from "../bridge/core";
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

// Frame math lives in the shared Rust core (shade-canvas `crop`).

export function resolveCropAspectRatio(
  preset: CropAspectRatioPreset,
  canvasWidth: number,
  canvasHeight: number,
): number | null {
  return (
    getCoreMath().crop_resolve_aspect_ratio(preset, canvasWidth, canvasHeight) ?? null
  );
}

/**
 * Frame after dragging `handle` by source-image pixel deltas, keeping `ratio`
 * (width / height) when given. Expansion beyond the source image is allowed.
 */
export function dragFrameHandle(
  start: FrameRect,
  handle: FrameResizeHandle,
  deltaX: number,
  deltaY: number,
  ratio: number | null,
): FrameRect {
  return getCoreMath().crop_drag_frame_handle(start, handle, deltaX, deltaY, ratio);
}

/** Resize the frame to `ratio` keeping its center (aspect preset picker). */
export function fitFrameToAspectRatio(frame: FrameRect, ratio: number): FrameRect {
  return getCoreMath().crop_fit_frame_to_aspect_ratio(frame, ratio);
}
