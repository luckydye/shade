import { getCoreMath } from "../../bridge/core";

export const CURVE_SAMPLE_INDICES = [64, 128, 192] as const;
export const CURVE_MIN_X = 0;
export const CURVE_MAX_X = 255;
export const IDENTITY_LUT = Array.from({ length: 256 }, (_, idx) => idx / 255);
export const LS_CURVE_IDENTITY = Array.from({ length: 256 }, () => 1.0);

export const TONE_THRESHOLD_BOUNDARIES = [
  { key: "shadows", label: "Shadows", value: 0.25 },
  { key: "midtones", label: "Midtones", value: 0.5 },
  { key: "highlights", label: "Highlights", value: 0.75 },
] as const;

export interface ControlPoint {
  x: number;
  y: number;
}

export interface EditableControlPoint extends ControlPoint {
  id: number;
}

export interface LuminanceHistogram {
  bins: number[];
  shadowsClipping: boolean;
  highlightsClipping: boolean;
}

export function clamp(value: number, min: number, max: number) {
  return Math.min(max, Math.max(min, value));
}

// --- Curve math (shared Rust core: shade-canvas `curve`) ---

export function normalizeInteriorPoint(point: ControlPoint): ControlPoint {
  return getCoreMath().curve_normalize_interior_point(point, "tone");
}

export function normalizeLsInteriorPoint(point: ControlPoint): ControlPoint {
  return getCoreMath().curve_normalize_interior_point(point, "ls");
}

export function normalizePoints(points: readonly ControlPoint[]): ControlPoint[] {
  return getCoreMath().curve_normalize_points([...points], "tone");
}

export function normalizeLsPoints(points: readonly ControlPoint[]): ControlPoint[] {
  return getCoreMath().curve_normalize_points([...points], "ls");
}

export function isEndpointPoint(point: ControlPoint) {
  return point.x === CURVE_MIN_X || point.x === CURVE_MAX_X;
}

export function buildLutFromPoints(points: readonly ControlPoint[]): number[] {
  return Array.from(getCoreMath().curve_build_lut([...points], "tone"));
}

export function buildLsCurveLutFromPoints(points: readonly ControlPoint[]): number[] {
  return Array.from(getCoreMath().curve_build_lut([...points], "ls"));
}

// --- SVG path helpers ---

function buildCurvePath(lut: readonly number[], maxY: number) {
  return lut
    .map((value, idx) => {
      const command = idx === 0 ? "M" : "L";
      const x = (idx / 255) * 100;
      const y = (1 - clamp(value, 0, maxY) / maxY) * 100;
      return `${command} ${x} ${y}`;
    })
    .join(" ");
}

export function curvePath(lut: readonly number[]) {
  return buildCurvePath(lut, 1);
}

export function lsCurvePath(lut: readonly number[]) {
  return buildCurvePath(lut, 2);
}

export function buildLuminanceHistogram(frame: ImageData): LuminanceHistogram {
  const { data } = frame;
  return getCoreMath().curve_luminance_histogram(
    frame.width,
    frame.height,
    new Uint8Array(data.buffer, data.byteOffset, data.byteLength),
  );
}

export function histogramPath(bins: readonly number[]) {
  if (bins.length === 0) {
    return "";
  }
  const step = bins.length === 1 ? 0 : 100 / (bins.length - 1);
  const top = bins.map((value, idx) => `L ${idx * step} ${(1 - value) * 100}`).join(" ");
  return `M 0 100 ${top} L 100 100 Z`;
}

export function remapPath(path: string, width: number, height: number, padding: number) {
  if (!path) {
    return "";
  }
  const innerWidth = Math.max(1, width - padding * 2);
  const innerHeight = Math.max(1, height - padding * 2);
  return path.replace(
    /([ML])\s+([0-9.]+)\s+([0-9.]+)/g,
    (_, command: string, x: string, y: string) => {
      const nextX = padding + (parseFloat(x) / 100) * innerWidth;
      const nextY = padding + (parseFloat(y) / 100) * innerHeight;
      return `${command} ${nextX} ${nextY}`;
    },
  );
}

export function sampleCurveValue(lut: readonly number[], x: number) {
  return getCoreMath().curve_sample_value(Float64Array.from(lut), x);
}

export function valueLabel(value: number, scale = 100) {
  if (!Number.isFinite(value)) {
    return "0";
  }
  return `${Math.round(value * scale)}`;
}
