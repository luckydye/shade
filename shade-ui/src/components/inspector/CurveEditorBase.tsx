import type { Accessor, Component } from "solid-js";
import {
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  Show,
  untrack,
} from "solid-js";
import { state, viewportToneSample } from "../../utils/editor-store";
import type { AdjustmentValues } from "../../types";
import { useOpenImage } from "../../utils/use-open-image";
import {
  buildLuminanceHistogram,
  type ControlPoint,
  clamp,
  type EditableControlPoint,
  histogramPath,
  isEndpointPoint,
  remapPath,
  sampleCurveValue,
  TONE_THRESHOLD_BOUNDARIES,
} from "./curve-utils";
import { curveSvg } from "./inspector-icons";

export type CurveEditorBaseProps = {
  label: string;
  valueLabel: string;
  parameterRowClass: string;
  curvePointCache: Accessor<Map<number, ControlPoint[]>>;
  defaultCurvePoints: Accessor<ControlPoint[]>;
  getStoredPoints: (
    adjustments: AdjustmentValues | null | undefined,
  ) => ControlPoint[] | undefined | null;
  onApplyCurve: (points: readonly ControlPoint[]) => Promise<unknown>;
  buildLut: (pts: readonly ControlPoint[]) => number[];
  normalizePoints: (pts: readonly ControlPoint[]) => ControlPoint[];
  normalizeInteriorPoint: (pt: ControlPoint) => ControlPoint;
  buildSvgCurvePath: (lut: readonly number[]) => string;
  /** Y-axis range: 1 for tone curve (0–1), 2 for LS curve (0–2) */
  yMax: 1 | 2;
  endpointResetY: (point: EditableControlPoint) => number;
  bottomLabels?: [string, string];
  showToneGuide?: boolean;
};

export const CurveEditorBase: Component<CurveEditorBaseProps> = (props) => {
  const [draggingId, setDraggingId] = createSignal<number | null>(null);
  const [hoveredId, setHoveredId] = createSignal<number | null>(null);
  const [pts, setPts] = createSignal<EditableControlPoint[]>([]);
  const [svgSize, setSvgSize] = createSignal({ width: 100, height: 160 });
  const luminanceHistogram = createMemo(() => {
    const frame = useOpenImage().backdropTile();
    return frame ? buildLuminanceHistogram(frame.image) : null;
  });
  let svgRef!: SVGSVGElement;
  let nextId = 0;
  let lastTapTime = 0;
  let lastTapId = -1;
  let clearCurveDragListeners: (() => void) | null = null;
  let dragStart:
    | {
        pointerX: number;
        pointerY: number;
        point: EditableControlPoint;
      }
    | null = null;

  createEffect(
    on(
      () => state.selectedLayerIdx,
      (layerIdx) => {
        untrack(() => {
          const layer = state.layers[layerIdx];
          if (layer?.kind !== "adjustment") {
            setPts([]);
            setDraggingId(null);
            setHoveredId(null);
            return;
          }
          const points =
            props.curvePointCache().get(layerIdx) ??
            props.getStoredPoints(layer.adjustments) ??
            props.defaultCurvePoints();
          nextId = 0;
          setPts(
            props
              .normalizePoints(points.length === 0 ? props.defaultCurvePoints() : points)
              .map((point) => ({ ...point, id: nextId++ })),
          );
          setDraggingId(null);
          setHoveredId(null);
        });
      },
    ),
  );

  const lut = () => props.buildLut(pts());
  const graphPadding = 0;
  const innerWidth = () => Math.max(1, svgSize().width - graphPadding * 2);
  const innerHeight = () => Math.max(1, svgSize().height - graphPadding * 2);
  const chartX = (value: number) => graphPadding + (value / 255) * innerWidth();
  const chartY = (value: number) =>
    graphPadding + ((props.yMax - value) / props.yMax) * innerHeight();
  const chartThresholdX = (value: number) => graphPadding + value * innerWidth();
  const curveSvgPath = () =>
    remapPath(
      props.buildSvgCurvePath(lut()),
      svgSize().width,
      svgSize().height,
      graphPadding,
    );
  const histogramSvgPath = () =>
    remapPath(
      histogramPath(luminanceHistogram()?.bins ?? []),
      svgSize().width,
      svgSize().height,
      graphPadding,
    );
  const hoveredToneGuide = createMemo(() => {
    if (!props.showToneGuide) return null;
    const x = viewportToneSample();
    if (x === null) return null;
    return { x: x * 255, y: sampleCurveValue(lut(), x * 255) };
  });

  onMount(() => {
    const updateSize = () => {
      const width = Math.max(1, Math.round(svgRef.clientWidth));
      const height = Math.max(1, Math.round(svgRef.clientHeight));
      setSvgSize({ width, height });
    };
    updateSize();
    const observer = new ResizeObserver(updateSize);
    observer.observe(svgRef);
    onCleanup(() => {
      observer.disconnect();
      clearCurveDragListeners?.();
    });
  });

  const svgCoords = (event: { clientX: number; clientY: number }) => {
    const point = svgRef.createSVGPoint();
    point.x = event.clientX;
    point.y = event.clientY;
    const ctm = svgRef.getScreenCTM();
    if (!ctm) {
      throw new Error("missing SVG screen transform");
    }
    const local = point.matrixTransform(ctm.inverse());
    const yMax = props.yMax;
    return {
      x: clamp(((local.x - graphPadding) / innerWidth()) * 255, 1, 254),
      y: clamp(yMax * (1 - (local.y - graphPadding) / innerHeight()), 0, yMax),
    };
  };

  const updateDraggingPoint = (clientX: number, clientY: number) => {
    const id = draggingId();
    if (id === null || !dragStart) return;
    const current = pts().find((point) => point.id === id);
    if (!current) throw new Error("dragged curve point not found");
    const rect = svgRef.getBoundingClientRect();
    const scaleX = svgSize().width / Math.max(rect.width, 1);
    const scaleY = svgSize().height / Math.max(rect.height, 1);
    const nextCoords = {
      x:
        dragStart.point.x +
        ((clientX - dragStart.pointerX) * scaleX * 255) / innerWidth(),
      y:
        dragStart.point.y -
        ((clientY - dragStart.pointerY) * scaleY * props.yMax) / innerHeight(),
    };
    const { x, y } = isEndpointPoint(current)
      ? { x: dragStart.point.x, y: clamp(nextCoords.y, 0, props.yMax) }
      : props.normalizeInteriorPoint(nextCoords);
    const next = pts()
      .map((point) => (point.id === id ? { ...point, x, y } : point))
      .sort((left, right) => left.x - right.x);
    setPts(next);
    void props.onApplyCurve(next);
  };

  const finishDraggingPoint = () => {
    clearCurveDragListeners?.();
    clearCurveDragListeners = null;
    dragStart = null;
    setDraggingId(null);
  };

  const trackPointerDrag = (pointerId: number) => {
    clearCurveDragListeners?.();
    const onPointerMove = (event: PointerEvent) => {
      if (event.pointerId !== pointerId) return;
      updateDraggingPoint(event.clientX, event.clientY);
    };
    const onPointerUp = (event: PointerEvent) => {
      if (event.pointerId !== pointerId) return;
      finishDraggingPoint();
    };
    const onPointerCancel = (event: PointerEvent) => {
      if (event.pointerId !== pointerId) return;
      finishDraggingPoint();
      setHoveredId(null);
    };
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
    clearCurveDragListeners = () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerCancel);
    };
  };

  const trackTouchDrag = (identifier: number) => {
    clearCurveDragListeners?.();
    const onTouchMove = (event: TouchEvent) => {
      const touch = findTouch(event.touches, identifier);
      if (!touch) return;
      event.preventDefault();
      updateDraggingPoint(touch.clientX, touch.clientY);
    };
    const onTouchEnd = (event: TouchEvent) => {
      const touch = findTouch(event.changedTouches, identifier);
      if (!touch) return;
      event.preventDefault();
      finishDraggingPoint();
    };
    const onTouchCancel = (event: TouchEvent) => {
      const touch = findTouch(event.changedTouches, identifier);
      if (!touch) return;
      finishDraggingPoint();
      setHoveredId(null);
    };
    window.addEventListener("touchmove", onTouchMove, { passive: false });
    window.addEventListener("touchend", onTouchEnd);
    window.addEventListener("touchcancel", onTouchCancel);
    clearCurveDragListeners = () => {
      window.removeEventListener("touchmove", onTouchMove);
      window.removeEventListener("touchend", onTouchEnd);
      window.removeEventListener("touchcancel", onTouchCancel);
    };
  };

  const startNewPointDrag = (clientX: number, clientY: number) => {
    const { x, y } = props.normalizeInteriorPoint(svgCoords({ clientX, clientY }));
    const id = nextId++;
    const next = [...pts(), { x, y, id }].sort((left, right) => left.x - right.x);
    setPts(next);
    void props.onApplyCurve(next);
    dragStart = { pointerX: clientX, pointerY: clientY, point: { x, y, id } };
    setDraggingId(id);
  };

  const startExistingPointDrag = (id: number, clientX: number, clientY: number) => {
    const point = pts().find((candidate) => candidate.id === id);
    if (!point) throw new Error("curve point not found");
    setHoveredId(id);
    const now = Date.now();
    if (now - lastTapTime < 300 && lastTapId === id) {
      lastTapTime = 0;
      if (isEndpointPoint(point)) {
        const resetY = props.endpointResetY(point);
        const next = pts()
          .map((candidate) =>
            candidate.id === id ? { ...candidate, y: resetY } : candidate,
          )
          .sort((left, right) => left.x - right.x);
        setPts(next);
        void props.onApplyCurve(next);
      } else {
        const next = pts().filter((candidate) => candidate.id !== id);
        setPts(next);
        void props.onApplyCurve(next);
      }
      finishDraggingPoint();
      setHoveredId(null);
      return false;
    }
    lastTapTime = now;
    lastTapId = id;
    dragStart = { pointerX: clientX, pointerY: clientY, point };
    setDraggingId(id);
    return true;
  };

  const findTouch = (touches: TouchList, identifier: number) => {
    for (let index = 0; index < touches.length; index += 1) {
      const touch = touches.item(index);
      if (touch?.identifier === identifier) return touch;
    }
    return null;
  };

  const midLinePath = () => {
    const p = graphPadding;
    const w = innerWidth();
    const h = innerHeight();
    if (props.yMax === 1) {
      return `M ${p} ${p + h} L ${p + w} ${p}`;
    }
    return `M ${p} ${p + h * 0.5} L ${p + w} ${p + h * 0.5}`;
  };

  return (
    <div
      class={`${props.parameterRowClass} mobile-slider-fade gap-y-1.5 transition-opacity duration-150`}
    >
      <span
        class="flex h-4 w-4 items-center justify-center text-[var(--text-subtle)] [&>svg]:h-4 [&>svg]:w-4"
        innerHTML={curveSvg}
      />
      <span class="self-center text-[12px] font-medium text-[var(--text-strong)]">
        {props.label}
      </span>
      <span class="self-center text-right text-[11px] font-medium tabular-nums text-[var(--text-value)]">
        {props.valueLabel}
      </span>
      <div class="col-start-2 col-end-4 overflow-hidden">
        <svg
          ref={svgRef!}
          viewBox={`0 0 ${svgSize().width} ${svgSize().height}`}
          class="block h-36 min-h-[136px] w-full select-none"
          style={{
            cursor: draggingId() !== null ? "grabbing" : "crosshair",
            "touch-action": "none",
          }}
          onPointerDown={(event) => {
            if (
              event.button !== 0 ||
              event.pointerType === "touch" ||
              event.target !== svgRef
            ) {
              return;
            }
            event.preventDefault();
            startNewPointDrag(event.clientX, event.clientY);
            trackPointerDrag(event.pointerId);
          }}
          onPointerLeave={() => setHoveredId(null)}
          onTouchStart={(event) => {
            if (event.touches.length !== 1) {
              finishDraggingPoint();
              return;
            }
            const touch = event.touches.item(0);
            if (!touch) {
              throw new Error("curve touch interaction requires an active touch point");
            }
            if (event.target === svgRef) {
              event.preventDefault();
              startNewPointDrag(touch.clientX, touch.clientY);
              trackTouchDrag(touch.identifier);
            }
          }}
        >
          <rect
            x={graphPadding}
            y={graphPadding}
            width={innerWidth()}
            height={innerHeight()}
            fill="var(--curve-bg)"
            pointer-events="none"
          />
          {TONE_THRESHOLD_BOUNDARIES.map((boundary) => (
            <line
              x1={chartThresholdX(boundary.value)}
              y1={graphPadding}
              x2={chartThresholdX(boundary.value)}
              y2={graphPadding + innerHeight()}
              stroke="var(--curve-guide)"
              stroke-width="0.7"
              stroke-dasharray="4 6"
              opacity="0.5"
              pointer-events="none"
            />
          ))}
          <Show when={histogramSvgPath()}>
            {(path) => (
              <path
                d={path()}
                fill="var(--curve-stroke)"
                fill-opacity="0.12"
                stroke="none"
                pointer-events="none"
              />
            )}
          </Show>
          <Show when={luminanceHistogram()?.shadowsClipping}>
            <line
              x1={graphPadding + 0.5}
              y1={graphPadding}
              x2={graphPadding + 0.5}
              y2={graphPadding + innerHeight()}
              stroke="#fff"
              stroke-width="1"
              opacity="0.55"
              pointer-events="none"
            />
          </Show>
          <Show when={luminanceHistogram()?.highlightsClipping}>
            <line
              x1={graphPadding + innerWidth() - 0.5}
              y1={graphPadding}
              x2={graphPadding + innerWidth() - 0.5}
              y2={graphPadding + innerHeight()}
              stroke="#fff"
              stroke-width="1"
              opacity="0.55"
              pointer-events="none"
            />
          </Show>
          <path
            d={midLinePath()}
            stroke="var(--curve-mid-line)"
            stroke-width="0.8"
            fill="none"
            pointer-events="none"
          />
          <path
            d={curveSvgPath()}
            stroke="var(--curve-stroke)"
            stroke-width="1.5"
            fill="none"
            pointer-events="none"
          />
          <Show when={hoveredToneGuide()}>
            {(guide) => (
              <>
                <line
                  x1={chartX(guide().x)}
                  y1={graphPadding}
                  x2={chartX(guide().x)}
                  y2={graphPadding + innerHeight()}
                  stroke="var(--curve-guide-mid)"
                  stroke-width="1"
                  stroke-dasharray="4 4"
                  opacity="0.9"
                  pointer-events="none"
                />
                <circle
                  cx={chartX(guide().x)}
                  cy={chartY(guide().y)}
                  r="4"
                  fill="var(--curve-guide-mid)"
                  stroke="var(--curve-point-stroke)"
                  stroke-width="1.5"
                  pointer-events="none"
                />
              </>
            )}
          </Show>
          {pts().map((point) => (
            <>
              <circle
                cx={chartX(point.x)}
                cy={chartY(point.y)}
                r="7"
                fill="none"
                stroke="var(--curve-stroke)"
                stroke-width="1.5"
                opacity={hoveredId() === point.id ? "0.75" : "0"}
                pointer-events="none"
              />
              <circle
                cx={chartX(point.x)}
                cy={chartY(point.y)}
                r="14"
                fill="transparent"
                stroke="none"
                style={{ cursor: draggingId() === point.id ? "grabbing" : "grab" }}
                onTouchStart={(event) => {
                  event.stopPropagation();
                  if (event.touches.length !== 1) {
                    finishDraggingPoint();
                    return;
                  }
                  const touch = event.touches.item(0);
                  if (!touch) {
                    throw new Error(
                      "curve point touch interaction requires an active touch point",
                    );
                  }
                  event.preventDefault();
                  if (!startExistingPointDrag(point.id, touch.clientX, touch.clientY)) {
                    return;
                  }
                  trackTouchDrag(touch.identifier);
                }}
                onPointerDown={(event) => {
                  if (event.button !== 0 || event.pointerType === "touch") return;
                  event.stopPropagation();
                  event.preventDefault();
                  if (!startExistingPointDrag(point.id, event.clientX, event.clientY)) {
                    return;
                  }
                  trackPointerDrag(event.pointerId);
                }}
              />
              <circle
                cx={chartX(point.x)}
                cy={chartY(point.y)}
                r="4.5"
                fill="var(--curve-stroke)"
                stroke="var(--curve-point-stroke)"
                stroke-width="1.5"
                pointer-events="none"
              />
            </>
          ))}
        </svg>
        <Show when={props.bottomLabels}>
          {(labels) => (
            <div class="mt-1 flex justify-between px-1">
              <span class="text-[10px] text-[var(--text-faint)]">{labels()[0]}</span>
              <span class="text-[10px] text-[var(--text-faint)]">{labels()[1]}</span>
            </div>
          )}
        </Show>
      </div>
    </div>
  );
};
