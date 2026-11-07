/**
 * Pure editor math of the shared Rust core (shade-canvas, exported by
 * shade-wasm), called synchronously on the UI thread. The host instantiates
 * the wasm module and installs it before rendering.
 */

import type {
  ControlPoint,
  LuminanceHistogram,
} from "../components/inspector/curve-utils";
import type { CropAspectRatioPreset, FrameResizeHandle } from "../utils/crop-aspect";
import type { FrameRect } from "../utils/editor-store";

export type CurveRange = "tone" | "ls";

export interface CoreMath {
  curve_normalize_interior_point(point: ControlPoint, range: CurveRange): ControlPoint;
  curve_normalize_points(points: ControlPoint[], range: CurveRange): ControlPoint[];
  curve_build_lut(points: ControlPoint[], range: CurveRange): Float64Array;
  curve_sample_value(lut: Float64Array, x: number): number;
  curve_luminance_histogram(
    width: number,
    height: number,
    rgba: Uint8Array,
  ): LuminanceHistogram;
  crop_resolve_aspect_ratio(
    preset: CropAspectRatioPreset,
    canvasWidth: number,
    canvasHeight: number,
  ): number | undefined;
  crop_drag_frame_handle(
    start: FrameRect,
    handle: FrameResizeHandle,
    deltaX: number,
    deltaY: number,
    ratio: number | null,
  ): FrameRect;
  crop_fit_frame_to_aspect_ratio(frame: FrameRect, ratio: number): FrameRect;
}

let _core: CoreMath | null = null;

export function setCoreMath(core: CoreMath): void {
  _core = core;
}

export function getCoreMath(): CoreMath {
  if (!_core) {
    throw new Error("core math not installed");
  }
  return _core;
}
