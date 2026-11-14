import { type Component, createSignal } from "solid-js";
import { setIsAdjustmentSliderActive } from "../utils/editor-store";
import { rgbToScopeVector, SCOPE_TARGETS } from "./ColorWheel";

const DISK = 120;
const CX = DISK / 2;
const CY = DISK / 2;
const RING_OUTER = DISK / 2 - 2;
const RING_INNER = RING_OUTER - 10;
const SCOPE_RADIUS = RING_INNER - 4;

export type GradingWheelProps = {
  /** Puck in vectorscope coordinates (x = +Cb, y = -Cr), unit disk. */
  x: number;
  y: number;
  onPuck: (x: number, y: number) => void;
};

/** Hue ring stops at the vectorscope angle of each primary / secondary. */
const HUE_GRADIENT = (() => {
  const stops = SCOPE_TARGETS.map((target) => {
    const v = rgbToScopeVector(target.rgb[0], target.rgb[1], target.rgb[2]);
    const angle = ((((Math.atan2(v.y, v.x) * 180) / Math.PI + 90) % 360) + 360) % 360;
    const [r, g, b] = target.rgb.map((c) => Math.round(c * 191 + 1));
    return { angle, color: `rgb(${r},${g},${b})` };
  }).sort((a, b) => a.angle - b.angle);
  const from = stops[0].angle;
  const list = stops.map((s) => `${s.color} ${s.angle - from}deg`);
  return `conic-gradient(from ${from}deg, ${list.join(", ")}, ${stops[0].color} 360deg)`;
})();

/** Colour balance wheel with a draggable puck. */
export const GradingWheel: Component<GradingWheelProps> = (props) => {
  let root!: HTMLDivElement;
  const [drag, setDrag] = createSignal<{
    startX: number;
    startY: number;
    px: number;
    py: number;
  } | null>(null);

  const setPuck = (x: number, y: number) => {
    const scale = 1 / Math.max(1, Math.hypot(x, y));
    props.onPuck(x * scale, y * scale);
  };
  const onPointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    root.setPointerCapture(event.pointerId);
    setIsAdjustmentSliderActive(true);
    setDrag({ startX: event.clientX, startY: event.clientY, px: props.x, py: props.y });
  };
  const onPointerMove = (event: PointerEvent) => {
    const d = drag();
    if (!d) return;
    const toLocal = DISK / root.getBoundingClientRect().width / SCOPE_RADIUS;
    setPuck(
      d.px + (event.clientX - d.startX) * toLocal,
      d.py + (event.clientY - d.startY) * toLocal,
    );
  };
  const onPointerUp = (event: PointerEvent) => {
    if (!drag()) return;
    root.releasePointerCapture(event.pointerId);
    setIsAdjustmentSliderActive(false);
    setDrag(null);
  };

  const disk = (radius: number) => ({
    left: `${CX - radius}px`,
    top: `${CY - radius}px`,
    width: `${radius * 2}px`,
    height: `${radius * 2}px`,
  });
  const ring = `radial-gradient(circle closest-side, transparent ${RING_INNER}px, #000 ${RING_INNER}px, #000 ${RING_OUTER}px, transparent ${RING_OUTER}px)`;
  const field =
    "radial-gradient(circle closest-side, rgba(0,0,0,0) 0%, rgba(0,0,0,0.22) 100%)";

  return (
    <div
      ref={root}
      role="application"
      aria-label="Color wheel"
      class="relative shrink-0 cursor-crosshair touch-none select-none"
      style={{ width: `${DISK}px`, height: `${DISK}px` }}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDblClick={() => props.onPuck(0, 0)}
    >
      <div
        class="absolute rounded-full bg-vectorscope-bg"
        style={{ ...disk(RING_OUTER) }}
      />
      <div
        class="absolute rounded-full"
        style={{
          ...disk(RING_OUTER),
          background: HUE_GRADIENT,
          opacity: 0.75,
          "mask-image": ring,
          "-webkit-mask-image": ring,
        }}
      />
      <div
        class="absolute rounded-full"
        style={{
          ...disk(SCOPE_RADIUS),
          background: HUE_GRADIENT,
          "mask-image": field,
          "-webkit-mask-image": field,
        }}
      />
      <svg class="absolute inset-0" width={DISK} height={DISK} aria-hidden="true">
        <title>Color wheel</title>
        <path
          d={`M${CX - SCOPE_RADIUS},${CY} H${CX + SCOPE_RADIUS} M${CX},${CY - SCOPE_RADIUS} V${CY + SCOPE_RADIUS}`}
          class="stroke-vectorscope-guide-soft"
          stroke-width="1"
        />
        <circle
          cx={CX + props.x * SCOPE_RADIUS}
          cy={CY + props.y * SCOPE_RADIUS}
          r="5"
          class="fill-curve-stroke stroke-vectorscope-point-stroke"
          stroke-width="1.5"
        />
      </svg>
    </div>
  );
};
