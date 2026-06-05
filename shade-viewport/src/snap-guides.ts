import type { Artboard, FitReference, ViewportCamera } from "./types";
import type { ScreenSize, WorldTransform } from "./transform";
import { buildTransform, screenToWorld } from "./transform";

export type SnapGuideAxis = "x" | "y";
export type SnapGuideKind = "edge" | "center" | "custom";
export type SnapGuideSource = "artboard" | "target";

export interface WorldRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SnapGuide {
  axis: SnapGuideAxis;
  value: number;
  kind: SnapGuideKind;
  source: SnapGuideSource;
  sourceId: string;
  label?: string;
  priority?: number;
}

export interface SnapTarget {
  id: string;
  bounds: WorldRect;
  include?: Array<"edges" | "center">;
}

export interface SnapGuideQuery {
  camera: ViewportCamera;
  screen: ScreenSize;
  fit: FitReference;
  artboards?: Artboard[];
  targets?: SnapTarget[];
  radiusPx?: number;
}

export interface DrawSnapGuideOptions {
  color?: string;
  lineWidth?: number;
  dash?: number[];
}

function pushRectGuides(
  guides: SnapGuide[],
  rect: WorldRect,
  source: SnapGuideSource,
  sourceId: string,
  include: Array<"edges" | "center"> = ["edges", "center"],
) {
  if (include.includes("edges")) {
    guides.push(
      { axis: "x", value: rect.x, kind: "edge", source, sourceId, label: "left" },
      {
        axis: "x",
        value: rect.x + rect.width,
        kind: "edge",
        source,
        sourceId,
        label: "right",
      },
      { axis: "y", value: rect.y, kind: "edge", source, sourceId, label: "top" },
      {
        axis: "y",
        value: rect.y + rect.height,
        kind: "edge",
        source,
        sourceId,
        label: "bottom",
      },
    );
  }

  if (include.includes("center")) {
    guides.push(
      {
        axis: "x",
        value: rect.x + rect.width / 2,
        kind: "center",
        source,
        sourceId,
        label: "center-x",
        priority: 1,
      },
      {
        axis: "y",
        value: rect.y + rect.height / 2,
        kind: "center",
        source,
        sourceId,
        label: "center-y",
        priority: 1,
      },
    );
  }
}

export function worldViewportBounds(
  camera: ViewportCamera,
  screen: ScreenSize,
  fit: FitReference,
  radiusPx = 0,
): WorldRect {
  const transform = buildTransform(camera, screen, fit);
  const topLeft = screenToWorld(0, 0, transform);
  const bottomRight = screenToWorld(screen.width, screen.height, transform);
  const padding = radiusPx / transform.scale;

  return {
    x: topLeft.x - padding,
    y: topLeft.y - padding,
    width: bottomRight.x - topLeft.x + padding * 2,
    height: bottomRight.y - topLeft.y + padding * 2,
  };
}

export function computeSnapGuides(query: SnapGuideQuery): SnapGuide[] {
  const radiusPx = query.radiusPx ?? 96;
  const bounds = worldViewportBounds(query.camera, query.screen, query.fit, radiusPx);
  const minX = bounds.x;
  const maxX = bounds.x + bounds.width;
  const minY = bounds.y;
  const maxY = bounds.y + bounds.height;
  const candidates: SnapGuide[] = [];

  for (const artboard of query.artboards ?? []) {
    pushRectGuides(
      candidates,
      {
        x: artboard.worldX,
        y: artboard.worldY,
        width: artboard.width,
        height: artboard.height,
      },
      "artboard",
      `artboard:${artboard.worldX},${artboard.worldY}`,
    );
  }

  for (const target of query.targets ?? []) {
    pushRectGuides(candidates, target.bounds, "target", target.id, target.include);
  }

  return candidates.filter((guide) =>
    guide.axis === "x"
      ? guide.value >= minX && guide.value <= maxX
      : guide.value >= minY && guide.value <= maxY,
  );
}

export function drawSnapGuides(
  ctx: CanvasRenderingContext2D,
  guides: readonly SnapGuide[],
  transform: WorldTransform,
  screen: ScreenSize,
  options: DrawSnapGuideOptions = {},
): void {
  if (guides.length === 0) return;

  ctx.save();
  ctx.strokeStyle = options.color ?? "rgba(96, 165, 250, 0.8)";
  ctx.lineWidth = options.lineWidth ?? 1;
  ctx.setLineDash(options.dash ?? [4, 4]);

  for (const guide of guides) {
    ctx.beginPath();
    if (guide.axis === "x") {
      const x = guide.value * transform.scale + transform.dx;
      ctx.moveTo(x, 0);
      ctx.lineTo(x, screen.height);
    } else {
      const y = guide.value * transform.scale + transform.dy;
      ctx.moveTo(0, y);
      ctx.lineTo(screen.width, y);
    }
    ctx.stroke();
  }

  ctx.restore();
}
