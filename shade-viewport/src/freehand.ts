import type { WorldTransform } from "./transform";

export interface FreehandPoint {
  x: number;
  y: number;
  pressure?: number;
  time?: number;
  velocity?: number;
  width?: number;
}

export interface FreehandBezierSegment {
  cp1x: number;
  cp1y: number;
  cp2x: number;
  cp2y: number;
  x: number;
  y: number;
  width?: number;
}

export interface FreehandPath {
  start: FreehandPoint | null;
  segments: FreehandBezierSegment[];
}

export interface FreehandStrokeStyle {
  color: string;
  width: number;
  opacity: number;
  lineCap: CanvasLineCap;
  lineJoin: CanvasLineJoin;
}

export interface FreehandStroke {
  points: FreehandPoint[];
  path: FreehandPath;
  style: FreehandStrokeStyle;
}

export interface FreehandStrokeOptions {
  // Minimum world-space distance between retained samples.
  minDistance?: number;
  // Ramer-Douglas-Peucker tolerance in world units. Set to 0 to keep all samples.
  simplifyTolerance?: number;
  // Catmull-Rom smoothing strength. 0 produces straight cubic segments, 1 is standard.
  smoothing?: number;
  // Maps sample velocity in world units/ms to per-point stroke width.
  velocityWidth?: FreehandVelocityWidthOptions;
  style?: Partial<FreehandStrokeStyle>;
}

export interface FreehandVelocityWidthOptions {
  // Lower bound in world units. Defaults to 50% of style.width.
  minWidth?: number;
  // Upper bound in world units. Defaults to 180% of style.width.
  maxWidth?: number;
  // Multiplier for velocity before clamping. Higher values react more strongly.
  scale?: number;
  // Blend factor for consecutive widths in [0,1]. Higher values smooth more.
  smoothing?: number;
  // By default faster strokes get wider. Set true for faster strokes to get thinner.
  invert?: boolean;
}

export interface FreehandStrokeBuilder {
  readonly points: readonly FreehandPoint[];
  addPoint(point: FreehandPoint): FreehandStroke;
  getStroke(): FreehandStroke;
  finish(): FreehandStroke;
  reset(firstPoint?: FreehandPoint): void;
}

const DEFAULT_STYLE: FreehandStrokeStyle = {
  color: "#ffffff",
  width: 8,
  opacity: 1,
  lineCap: "round",
  lineJoin: "round",
};

function resolveStyle(style: Partial<FreehandStrokeStyle> | undefined): FreehandStrokeStyle {
  return { ...DEFAULT_STYLE, ...style };
}

function clonePoint(point: FreehandPoint): FreehandPoint {
  return {
    x: point.x,
    y: point.y,
    pressure: point.pressure,
    time: point.time,
    velocity: point.velocity,
    width: point.width,
  };
}

function distanceSq(a: FreehandPoint, b: FreehandPoint): number {
  const dx = a.x - b.x;
  const dy = a.y - b.y;
  return dx * dx + dy * dy;
}

function pointSegmentDistanceSq(point: FreehandPoint, start: FreehandPoint, end: FreehandPoint): number {
  const dx = end.x - start.x;
  const dy = end.y - start.y;
  const lenSq = dx * dx + dy * dy;
  if (lenSq === 0) return distanceSq(point, start);

  const t = Math.max(
    0,
    Math.min(1, ((point.x - start.x) * dx + (point.y - start.y) * dy) / lenSq),
  );
  const px = start.x + t * dx;
  const py = start.y + t * dy;
  const ox = point.x - px;
  const oy = point.y - py;
  return ox * ox + oy * oy;
}

export function filterFreehandPoints(
  points: readonly FreehandPoint[],
  minDistance = 0,
): FreehandPoint[] {
  if (points.length === 0) return [];
  if (minDistance <= 0) return points.map(clonePoint);

  const minDistanceSq = minDistance * minDistance;
  const filtered: FreehandPoint[] = [clonePoint(points[0])];
  for (let i = 1; i < points.length; i++) {
    const point = points[i];
    if (distanceSq(point, filtered[filtered.length - 1]) >= minDistanceSq) {
      filtered.push(clonePoint(point));
    }
  }

  const last = points[points.length - 1];
  const lastFiltered = filtered[filtered.length - 1];
  if (distanceSq(last, lastFiltered) > 0) {
    filtered.push(clonePoint(last));
  }
  return filtered;
}

export function simplifyFreehandPoints(
  points: readonly FreehandPoint[],
  tolerance = 0,
): FreehandPoint[] {
  if (points.length <= 2 || tolerance <= 0) return points.map(clonePoint);

  const toleranceSq = tolerance * tolerance;
  const keep = new Array<boolean>(points.length).fill(false);
  keep[0] = true;
  keep[points.length - 1] = true;

  const stack: Array<[number, number]> = [[0, points.length - 1]];
  while (stack.length > 0) {
    const [startIndex, endIndex] = stack.pop()!;
    let maxDistanceSq = 0;
    let maxIndex = -1;

    for (let i = startIndex + 1; i < endIndex; i++) {
      const distSq = pointSegmentDistanceSq(points[i], points[startIndex], points[endIndex]);
      if (distSq > maxDistanceSq) {
        maxDistanceSq = distSq;
        maxIndex = i;
      }
    }

    if (maxIndex !== -1 && maxDistanceSq > toleranceSq) {
      keep[maxIndex] = true;
      stack.push([startIndex, maxIndex], [maxIndex, endIndex]);
    }
  }

  const simplified: FreehandPoint[] = [];
  for (let i = 0; i < points.length; i++) {
    if (keep[i]) simplified.push(clonePoint(points[i]));
  }
  return simplified;
}

function addVelocityWidths(
  points: readonly FreehandPoint[],
  style: FreehandStrokeStyle,
  options: FreehandVelocityWidthOptions | undefined,
): FreehandPoint[] {
  const scaled = points.map(clonePoint);
  if (scaled.length === 0) return scaled;
  if (!options) {
    for (const point of scaled) point.width = point.width ?? style.width;
    return scaled;
  }

  const minWidth = options.minWidth ?? style.width * 0.5;
  const maxWidth = options.maxWidth ?? style.width * 1.8;
  const velocityScale = options.scale ?? 10;
  const smoothing = Math.max(0, Math.min(1, options.smoothing ?? 0.65));
  const range = Math.max(0, maxWidth - minWidth);
  let previousWidth = style.width;

  scaled[0].velocity = scaled[0].velocity ?? 0;
  scaled[0].width = Math.max(minWidth, Math.min(maxWidth, scaled[0].width ?? style.width));

  for (let i = 1; i < scaled.length; i++) {
    const previous = scaled[i - 1];
    const point = scaled[i];
    const dt = Math.max(1, (point.time ?? i) - (previous.time ?? i - 1));
    const velocity = Math.sqrt(distanceSq(point, previous)) / dt;
    const normalized = Math.max(0, Math.min(1, velocity * velocityScale));
    const t = options.invert ? 1 - normalized : normalized;
    const targetWidth = minWidth + range * t;
    const width = previousWidth * smoothing + targetWidth * (1 - smoothing);

    point.velocity = velocity;
    point.width = Math.max(minWidth, Math.min(maxWidth, width));
    previousWidth = point.width;
  }

  return scaled;
}

export function buildFreehandPath(
  points: readonly FreehandPoint[],
  options: Pick<
    FreehandStrokeOptions,
    "minDistance" | "simplifyTolerance" | "smoothing" | "style" | "velocityWidth"
  > = {},
): FreehandPath {
  const style = resolveStyle(options.style);
  const filtered = filterFreehandPoints(points, options.minDistance ?? 0);
  const sized = addVelocityWidths(filtered, style, options.velocityWidth);
  const simplified = simplifyFreehandPoints(sized, options.simplifyTolerance ?? 0);
  if (simplified.length === 0) return { start: null, segments: [] };

  const smoothing = Math.max(0, Math.min(1, options.smoothing ?? 1));
  const segments: FreehandBezierSegment[] = [];

  for (let i = 0; i < simplified.length - 1; i++) {
    const p0 = simplified[Math.max(0, i - 1)];
    const p1 = simplified[i];
    const p2 = simplified[i + 1];
    const p3 = simplified[Math.min(simplified.length - 1, i + 2)];
    const k = smoothing / 6;

    segments.push({
      cp1x: p1.x + (p2.x - p0.x) * k,
      cp1y: p1.y + (p2.y - p0.y) * k,
      cp2x: p2.x - (p3.x - p1.x) * k,
      cp2y: p2.y - (p3.y - p1.y) * k,
      x: p2.x,
      y: p2.y,
      width:
        p1.width === undefined && p2.width === undefined
          ? undefined
          : ((p1.width ?? style.width) + (p2.width ?? style.width)) / 2,
    });
  }

  return { start: clonePoint(simplified[0]), segments };
}

export function buildFreehandStroke(
  points: readonly FreehandPoint[],
  options: FreehandStrokeOptions = {},
): FreehandStroke {
  const style = resolveStyle(options.style);
  const retained = addVelocityWidths(
    filterFreehandPoints(points, options.minDistance ?? 0),
    style,
    options.velocityWidth,
  );
  return {
    points: retained,
    path: buildFreehandPath(retained, options),
    style,
  };
}

export function createFreehandStrokeBuilder(
  options: FreehandStrokeOptions = {},
): FreehandStrokeBuilder {
  let points: FreehandPoint[] = [];

  function makeStroke(): FreehandStroke {
    return buildFreehandStroke(points, options);
  }

  return {
    get points() {
      return points;
    },
    addPoint(point) {
      const minDistance = options.minDistance ?? 0;
      const farEnough =
        points.length === 0 ||
        minDistance <= 0 ||
        distanceSq(point, points[points.length - 1]) >= minDistance * minDistance;
      if (farEnough) {
        points.push(clonePoint(point));
      }
      return makeStroke();
    },
    getStroke() {
      return makeStroke();
    },
    finish() {
      return makeStroke();
    },
    reset(firstPoint) {
      points = firstPoint ? [clonePoint(firstPoint)] : [];
    },
  };
}

export function drawFreehandPath(
  ctx: CanvasRenderingContext2D,
  path: FreehandPath,
  transform: WorldTransform,
  style: FreehandStrokeStyle = DEFAULT_STYLE,
): void {
  if (!path.start) return;

  ctx.save();
  ctx.globalAlpha *= style.opacity;
  ctx.strokeStyle = style.color;
  ctx.fillStyle = style.color;
  ctx.lineCap = style.lineCap;
  ctx.lineJoin = style.lineJoin;

  const startX = path.start.x * transform.scale + transform.dx;
  const startY = path.start.y * transform.scale + transform.dy;
  const startWidth = path.start.width ?? style.width;
  const screenWidth = Math.max(0.5, startWidth * transform.scale);

  if (path.segments.length === 0) {
    ctx.beginPath();
    ctx.arc(startX, startY, screenWidth / 2, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
    return;
  }

  let fromX = startX;
  let fromY = startY;
  for (const segment of path.segments) {
    ctx.lineWidth = Math.max(0.5, (segment.width ?? style.width) * transform.scale);
    ctx.beginPath();
    ctx.moveTo(fromX, fromY);
    ctx.bezierCurveTo(
      segment.cp1x * transform.scale + transform.dx,
      segment.cp1y * transform.scale + transform.dy,
      segment.cp2x * transform.scale + transform.dx,
      segment.cp2y * transform.scale + transform.dy,
      segment.x * transform.scale + transform.dx,
      segment.y * transform.scale + transform.dy,
    );
    ctx.stroke();
    fromX = segment.x * transform.scale + transform.dx;
    fromY = segment.y * transform.scale + transform.dy;
  }
  ctx.restore();
}

export function drawFreehandStroke(
  ctx: CanvasRenderingContext2D,
  stroke: FreehandStroke,
  transform: WorldTransform,
): void {
  drawFreehandPath(ctx, stroke.path, transform, stroke.style);
}
