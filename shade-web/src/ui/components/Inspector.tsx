import {
  type Component,
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  on,
  Show,
  Switch,
} from "solid-js";
import type {
  ArtboardBackgroundColor,
  ColorValues,
  ColorWheelValues,
  ImageTransformValues,
} from "../types";
import {
  CROP_ASPECT_RATIO_OPTIONS,
  type CropAspectRatioPreset,
  fitFrameToAspectRatio,
  resolveCropAspectRatio,
} from "../utils/crop-aspect";
import {
  type ArtboardSource,
  cropAspectRatioPreset,
  type FrameRect,
  getLayerDefaultName,
  getLayerDisplayName,
  getSelectedArtboard,
  getSelectedFrame,
  isAdjustmentSliderActive,
  isDrawerOpen,
  type LayerInfo,
  setCropAspectRatioPreset,
  setIsDrawerOpen,
  setWhiteBalancePickerLayerIdx,
  state,
  whiteBalancePickerLayerIdx,
} from "../utils/editor-store";
import { useLayerStack } from "../utils/use-layer-stack";
import { useOpenImage } from "../utils/use-open-image";
import { usePresets } from "../utils/use-presets";
import { useSnapshotList } from "../utils/use-snapshot-list";
import { Button } from "./Button";
import { buildVectorScope, VectorScope, type WheelPoint } from "./ColorWheel";
import { GradingWheel } from "./GradingWheel";
import { CurvesEditor } from "./inspector/CurvesEditor";
import {
  type ControlPoint,
  CURVE_SAMPLE_INDICES,
  IDENTITY_LUT,
  LS_CURVE_IDENTITY,
  normalizeLsPoints,
  normalizePoints,
  valueLabel,
} from "./inspector/curve-utils";
import {
  ADD_LAYER_FOCI,
  colorEditParams,
  DEFAULT_COLOR,
  DEFAULT_COLOR_WHEEL,
  DEFAULT_CURVES,
  DEFAULT_DENOISE,
  DEFAULT_GLOW,
  DEFAULT_GRAIN,
  DEFAULT_HSL,
  DEFAULT_SHARPEN,
  DEFAULT_TONE,
  DEFAULT_VIGNETTE,
  focusLabels,
  HSL_TAB_STYLES,
  inferFocus,
  type MobileLayerFocus,
} from "./inspector/inspector-constants";
import {
  circleSvg,
  denoiseSvg,
  dropletSvg,
  focusGlyphs,
  grainSvg,
  hslSvg,
  sparkSvg,
  toneSvg,
  trashSvg,
} from "./inspector/inspector-icons";
import { LsCurveEditor } from "./inspector/LsCurveEditor";
import { Slider } from "./Slider";
import { TextLayerEditor } from "./TextLayerEditor";

type LayerDropTarget = { layerIdx: number; position: "before" | "after" };
const MIN_PRESETS_PANEL_HEIGHT = 180;
const DEFAULT_PRESETS_PANEL_HEIGHT = 280;
const MIN_ADJUSTMENTS_PANEL_HEIGHT = 220;

const VECTORSCOPE_TOGGLE_SVG = `
<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <circle cx="8" cy="8" r="5.5" />
  <circle cx="8" cy="8" r="1.5" />
  <line x1="8" y1="2.5" x2="8" y2="13.5" />
  <line x1="2.5" y1="8" x2="13.5" y2="8" />
</svg>`;
const COLOR_ZONES = ["lift", "gamma", "gain"] as const;
type ColorZone = (typeof COLOR_ZONES)[number];

const RESET_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 8a5.5 5.5 0 1 0 1.6-3.9L2.5 5.7"/><path d="M2.5 2.5v3.2h3.2"/></svg>`;

const WHITE_BALANCE_PICKER_SVG = `
<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d="m10.5 2 3.5 3.5" />
  <path d="m8.9 3.6 3.5 3.5" />
  <path d="m12.3 5.6-6.8 6.8-3.2 1.3 1.3-3.2 6.8-6.8" />
  <path d="m4.4 11.6 1 1" />
</svg>`;
const HSL_WHEEL_BASE_ANGLES = {
  red: 0,
  green: 120,
  blue: 240,
} as const;

function clampHslWheelValue(value: number) {
  return Math.max(-1, Math.min(1, value));
}

function wrapDegrees(value: number) {
  return ((value % 360) + 360) % 360;
}

function shortestAngleDelta(from: number, to: number) {
  const delta = wrapDegrees(to - from);
  return delta > 180 ? delta - 360 : delta;
}

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function getLayerMaskDisplayName(layer: LayerInfo) {
  if (!layer.mask_params) {
    throw new Error("masked layer is missing mask parameters");
  }
  switch (layer.mask_params.kind) {
    case "linear":
      return "Linear Mask";
    case "radial":
      return "Radial Mask";
    case "brush":
      return "Brush Mask";
    case "subject":
      return "Subject Mask";
    default:
      throw new Error(`unknown mask kind: ${String(layer.mask_params.kind)}`);
  }
}

const LayerTypeIcon: Component<{ layer: LayerInfo }> = (props) => {
  if (props.layer.kind === "adjustment") {
    return (
      <span
        class="flex h-4 w-4 items-center justify-center style-text-faint [&>svg]:h-4 [&>svg]:w-4"
        innerHTML={sparkSvg}
      />
    );
  }
  if (props.layer.kind === "text") {
    return (
      <span class="flex h-4 w-4 items-center justify-center style-text-faint">
        T
      </span>
    );
  }
  return (
    <span class="inline-block h-4 w-4 rounded-sm border style-border" />
  );
};

const SectionHeader: Component<{ title: string; detail?: string | (() => string) }> = (
  props,
) => (
  <div class="mobile-slider-fade mb-4xs flex items-center justify-between gap-3xs py-1.5 transition-opacity duration-150 uppercase">
    <div class="type-heading style-text opacity-50">{props.title}</div>
    <Show when={props.detail}>
      {(detail) => {
        const value = () => {
          const d = detail();
          return typeof d === "function" ? d() : d;
        };
        return (
          <div class="type-value style-text-muted">
            {value()}
          </div>
        );
      }}
    </Show>
  </div>
);

const EmptyState: Component<{ children: JSX.Element }> = (props) => (
  <div class="rounded-sm border border-dashed style-border style-surface-subtle px-3xs py-2xs text-sm style-text-faint">
    {props.children}
  </div>
);

const Separator: Component = () => <div class="h-px bg-(--style-border-subtle)" />;

const Toggle: Component<{ checked: boolean; onChange: () => void }> = (props) => (
  <button
    type="button"
    role="switch"
    aria-checked={props.checked}
    onClick={props.onChange}
    class={`relative inline-flex h-4 w-7 shrink-0 items-center rounded-full transition-colors ${
      props.checked
        ? "bg-(--style-text-strong)"
        : "border border-(--style-surface-backdrop) style-surface-input"
    }`}
  >
    <span
      class={`inline-block h-3 w-3 rounded-full transition-transform ${
        props.checked
          ? "translate-x-3.5 style-surface-input"
          : "translate-x-0.5 style-surface-inactive"
      }`}
    />
  </button>
);

const ControlSection: Component<{ title: string; children: JSX.Element }> = (props) => (
  <section class="flex flex-col gap-4xs px-5xs">
    <SectionHeader title={props.title} />
    <div class="flex flex-col">{props.children}</div>
    <Separator />
  </section>
);

function imageSourceDetail(source: ArtboardSource) {
  switch (source.kind) {
    case "path":
      return {
        filename: source.path.split(/[\\/]/).pop() ?? source.path,
        location: source.path,
        source: "Disk",
        date: null,
        size: null,
        fileType: null,
      };
    case "file":
      return {
        filename: source.file.name,
        location: "Imported file",
        source: "File",
        date: source.file.lastModified,
        size: source.file.size,
        fileType: source.file.type || "Unknown",
      };
    default:
      throw new Error("unsupported artboard source");
  }
}

function formatImageDate(value: number | null | undefined) {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return null;
  }
  return new Date(value).toLocaleString();
}

function formatFileSize(value: number | null | undefined) {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return null;
  }
  return new Intl.NumberFormat(undefined, {
    maximumFractionDigits: value >= 1024 * 1024 ? 1 : 0,
    style: "unit",
    unit: value >= 1024 * 1024 ? "megabyte" : value >= 1024 ? "kilobyte" : "byte",
    unitDisplay: "short",
  }).format(value / (value >= 1024 * 1024 ? 1024 * 1024 : value >= 1024 ? 1024 : 1));
}

function formatRating(value: number | null | undefined) {
  return typeof value === "number" && Number.isFinite(value) ? `${value} / 5` : null;
}

export const Inspector: Component = () => {
  const layers = useLayerStack();
  const [layerFocusOverrides, setLayerFocusOverrides] = createSignal(
    new Map<number, MobileLayerFocus>(),
  );
  const [curvePointCache, setCurvePointCache] = createSignal(
    new Map<number, ControlPoint[]>(),
  );
  const [lsCurvePointCache, setLsCurvePointCache] = createSignal(
    new Map<number, ControlPoint[]>(),
  );
  createEffect(
    on(
      () => `${state.canvasWidth}x${state.canvasHeight}`,
      (key, prevKey) => {
        if (prevKey !== undefined && prevKey !== key) {
          setCurvePointCache(new Map());
          setLsCurvePointCache(new Map());
        }
      },
    ),
  );
  const [pendingAddedLayerFocus, setPendingAddedLayerFocus] =
    createSignal<MobileLayerFocus | null>(null);
  const [isPickerOpen, setIsPickerOpen] = createSignal(false);
  const [hslTab, setHslTab] = createSignal<"red" | "green" | "blue">("red");
  const [hslControlMode, setHslControlMode] = createSignal<"sliders" | "scope">(
    "sliders",
  );
  const [presetsPanelHeight, setPresetsPanelHeight] = createSignal(
    DEFAULT_PRESETS_PANEL_HEIGHT,
  );
  const {
    presets,
    refetch: refetchPresets,
    savePreset,
    deletePreset,
    renamePreset,
  } = usePresets();
  const { snapshots, refetch: refetchSnapshots, saveSnapshot } = useSnapshotList();
  const [presetStatus, setPresetStatus] = createSignal<string | null>(null);
  const [isPresetBusy, setIsPresetBusy] = createSignal(false);
  const [editingPresetName, setEditingPresetName] = createSignal<string | null>(null);
  const [editingPresetValue, setEditingPresetValue] = createSignal("");
  const [editingLayerIdx, setEditingLayerIdx] = createSignal<number | null>(null);
  const [editingLayerName, setEditingLayerName] = createSignal("");
  const [draggedLayerIdx, setDraggedLayerIdx] = createSignal<number | null>(null);
  const [dropTarget, setDropTarget] = createSignal<LayerDropTarget | null>(null);
  let desktopLayerListRef: HTMLDivElement | undefined;

  const selectedLayer = () => state.layers[state.selectedLayerIdx];
  const selectedArtboard = () => getSelectedArtboard();
  const selectedImageLayer = () => {
    const layer = selectedLayer();
    return layer?.kind === "image" ? layer : null;
  };
  const selectedAdjustmentLayer = () => {
    const layer = selectedLayer();
    return layer?.kind === "adjustment" ? layer : null;
  };
  const selectedTextLayer = () => {
    const layer = selectedLayer();
    return layer?.kind === "text" ? layer : null;
  };
  const selectedAdjustmentLayerOrThrow = () => {
    const layer = selectedAdjustmentLayer();
    if (!layer) throw new Error("selected layer is not an adjustment layer");
    return layer;
  };
  const defaultCurvePoints = () =>
    normalizePoints(CURVE_SAMPLE_INDICES.map((x) => ({ x, y: IDENTITY_LUT[x] })));
  const defaultLsCurvePoints = () =>
    normalizeLsPoints(CURVE_SAMPLE_INDICES.map((x) => ({ x, y: LS_CURVE_IDENTITY[x] })));

  const tone = () =>
    selectedAdjustmentLayer()?.adjustments?.tone ?? {
      ...DEFAULT_TONE,
    };
  const curves = () => selectedAdjustmentLayer()?.adjustments?.curves ?? DEFAULT_CURVES;
  const color = (): ColorValues => ({
    ...DEFAULT_COLOR,
    ...(selectedAdjustmentLayer()?.adjustments?.color ?? {}),
  });
  const vignette = () =>
    selectedAdjustmentLayer()?.adjustments?.vignette ?? DEFAULT_VIGNETTE;
  const sharpen = () =>
    selectedAdjustmentLayer()?.adjustments?.sharpen ?? DEFAULT_SHARPEN;
  const grain = () => selectedAdjustmentLayer()?.adjustments?.grain ?? DEFAULT_GRAIN;
  const glow = () => selectedAdjustmentLayer()?.adjustments?.glow ?? DEFAULT_GLOW;
  const hsl = () => selectedAdjustmentLayer()?.adjustments?.hsl ?? DEFAULT_HSL;
  const denoise = () =>
    selectedAdjustmentLayer()?.adjustments?.denoise ?? DEFAULT_DENOISE;
  const vectorScope = createMemo(() => {
    const tile = useOpenImage().backdropTile();
    return tile ? buildVectorScope(tile.image) : null;
  });

  const clearLayerDragState = () => {
    setDraggedLayerIdx(null);
    setDropTarget(null);
  };

  const updateLayerDropTarget = (target: LayerDropTarget) => {
    setDropTarget(target);
  };

  const commitLayerDrop = async () => {
    const fromIdx = draggedLayerIdx();
    const target = dropTarget();
    clearLayerDragState();
    if (fromIdx === null || target === null) {
      return;
    }
    await layers.moveLayer(
      fromIdx,
      target.position === "before" ? target.layerIdx + 1 : target.layerIdx,
    );
  };

  const resolveDesktopDropTarget = (container: HTMLDivElement, clientY: number) => {
    const rows = Array.from(
      container.querySelectorAll<HTMLDivElement>("[data-layer-idx]"),
    );
    if (rows.length === 0) {
      return null;
    }
    for (const row of rows) {
      const layerIdx = Number(row.dataset.layerIdx);
      if (!Number.isInteger(layerIdx)) {
        throw new Error("desktop layer row is missing a valid layer index");
      }
      const bounds = row.getBoundingClientRect();
      const midY = bounds.top + bounds.height * 0.5;
      if (clientY < midY) {
        return { layerIdx, position: "before" } as LayerDropTarget;
      }
      if (clientY <= bounds.bottom) {
        return { layerIdx, position: "after" } as LayerDropTarget;
      }
    }
    const lastLayerIdx = Number(rows[rows.length - 1]?.dataset.layerIdx);
    if (!Number.isInteger(lastLayerIdx)) {
      throw new Error("desktop layer row is missing a valid layer index");
    }
    return { layerIdx: lastLayerIdx, position: "after" } as LayerDropTarget;
  };

  const getDesktopDropCursorStyle = () => {
    const container = desktopLayerListRef;
    const target = dropTarget();
    if (!container || !target) {
      return { opacity: 0 };
    }
    const row = container.querySelector<HTMLDivElement>(
      `[data-layer-idx="${target.layerIdx}"]`,
    );
    if (!row) {
      return { opacity: 0 };
    }
    const containerBounds = container.getBoundingClientRect();
    const rowBounds = row.getBoundingClientRect();
    const rows = Array.from(
      container.querySelectorAll<HTMLDivElement>("[data-layer-idx]"),
    );
    const rowIndex = rows.findIndex(
      (candidate) => Number(candidate.dataset.layerIdx) === target.layerIdx,
    );
    if (rowIndex < 0) {
      return { opacity: 0 };
    }
    const previousRow = rows[rowIndex - 1];
    const nextRow = rows[rowIndex + 1];
    const top =
      target.position === "before"
        ? previousRow
          ? (previousRow.getBoundingClientRect().bottom + rowBounds.top) * 0.5 -
            containerBounds.top
          : rowBounds.top - containerBounds.top
        : nextRow
          ? (rowBounds.bottom + nextRow.getBoundingClientRect().top) * 0.5 -
            containerBounds.top
          : rowBounds.bottom - containerBounds.top;
    return {
      opacity: 1,
      transform: `translateY(${top}px)`,
    };
  };

  const startDesktopLayerDrag = (event: PointerEvent, layerIdx: number) => {
    if (event.button !== 0) {
      return;
    }
    event.preventDefault();
    setDraggedLayerIdx(layerIdx);
    const onPointerMove = (moveEvent: PointerEvent) => {
      const container = desktopLayerListRef;
      if (!container) {
        throw new Error("desktop layer list is required for drag reordering");
      }
      const target = resolveDesktopDropTarget(container, moveEvent.clientY);
      if (target) {
        updateLayerDropTarget(target);
      }
    };
    const onPointerUp = () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      void commitLayerDrop();
    };
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp, { once: true });
    onPointerMove(event);
  };

  const startPresetsPanelResize = (event: PointerEvent) => {
    if (event.button !== 0) {
      return;
    }
    event.preventDefault();
    const startY = event.clientY;
    const startHeight = presetsPanelHeight();
    const onPointerMove = (moveEvent: PointerEvent) => {
      const maxHeight = Math.max(
        MIN_PRESETS_PANEL_HEIGHT,
        window.innerHeight - MIN_ADJUSTMENTS_PANEL_HEIGHT,
      );
      const nextHeight = startHeight - (moveEvent.clientY - startY);
      setPresetsPanelHeight(
        Math.max(MIN_PRESETS_PANEL_HEIGHT, Math.min(maxHeight, nextHeight)),
      );
    };
    const onPointerUp = () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
    };
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp, { once: true });
  };

  const applyCurves = (points: readonly ControlPoint[]) => {
    const normalizedPoints = normalizePoints(points);
    setCurvePointCache((prev) =>
      new Map(prev).set(state.selectedLayerIdx, normalizedPoints),
    );
    return layers.applyEdit({
      layer_idx: state.selectedLayerIdx,
      op: "curves",
      curve_points: normalizedPoints,
    });
  };

  const applyLsCurve = (points: readonly ControlPoint[]) => {
    const normalizedPoints = normalizeLsPoints(points);
    setLsCurvePointCache((prev) =>
      new Map(prev).set(state.selectedLayerIdx, normalizedPoints),
    );
    return layers.applyEdit({
      layer_idx: state.selectedLayerIdx,
      op: "ls_curve",
      curve_points: normalizedPoints,
    });
  };

  const applyHsl = (next: Partial<ReturnType<typeof hsl>>) => {
    const current = hsl();
    return layers.applyEdit({
      layer_idx: state.selectedLayerIdx,
      op: "hsl",
      red_hue: next.red_hue ?? current.red_hue,
      red_sat: next.red_sat ?? current.red_sat,
      red_lum: next.red_lum ?? current.red_lum,
      green_hue: next.green_hue ?? current.green_hue,
      green_sat: next.green_sat ?? current.green_sat,
      green_lum: next.green_lum ?? current.green_lum,
      blue_hue: next.blue_hue ?? current.blue_hue,
      blue_sat: next.blue_sat ?? current.blue_sat,
      blue_lum: next.blue_lum ?? current.blue_lum,
    });
  };

  const applyTone = (overrides: Partial<ReturnType<typeof tone>>) => {
    selectedAdjustmentLayerOrThrow();
    const t = tone();
    void layers.applyEdit({
      layer_idx: state.selectedLayerIdx,
      op: "tone",
      exposure: overrides.exposure ?? t.exposure,
      contrast: overrides.contrast ?? t.contrast,
      blacks: overrides.blacks ?? t.blacks,
      whites: overrides.whites ?? t.whites,
      highlights: overrides.highlights ?? t.highlights,
      shadows: overrides.shadows ?? t.shadows,
      gamma: overrides.gamma ?? t.gamma,
    });
  };

  const applyColor = (overrides: Partial<ColorValues>) => {
    selectedAdjustmentLayerOrThrow();
    const c = color();
    void layers.applyEdit({
      layer_idx: state.selectedLayerIdx,
      ...colorEditParams({ ...c, ...overrides }),
    });
  };

  const HslSection: Component = () => {
    const accentColor = () => HSL_TAB_STYLES[hslTab()].accentColor;
    const huePoints = createMemo<WheelPoint[]>(() => [
      {
        id: 0,
        angle: wrapDegrees(HSL_WHEEL_BASE_ANGLES.red + hsl().red_hue * 180),
        radius: Math.max(0, Math.min(2, hsl().red_sat + 1)),
        color: HSL_TAB_STYLES.red.accentColor,
      },
      {
        id: 1,
        angle: wrapDegrees(HSL_WHEEL_BASE_ANGLES.green + hsl().green_hue * 180),
        radius: Math.max(0, Math.min(2, hsl().green_sat + 1)),
        color: HSL_TAB_STYLES.green.accentColor,
      },
      {
        id: 2,
        angle: wrapDegrees(HSL_WHEEL_BASE_ANGLES.blue + hsl().blue_hue * 180),
        radius: Math.max(0, Math.min(2, hsl().blue_sat + 1)),
        color: HSL_TAB_STYLES.blue.accentColor,
      },
    ]);
    const activePointId = () => (hslTab() === "red" ? 0 : hslTab() === "green" ? 1 : 2);
    const applyHueWheel = (points: WheelPoint[]) => {
      const findPoint = (id: number) => {
        const point = points.find((candidate) => candidate.id === id);
        if (!point) {
          throw new Error(`missing hue wheel point ${id}`);
        }
        return point;
      };
      const redPoint = findPoint(0);
      const greenPoint = findPoint(1);
      const bluePoint = findPoint(2);
      selectedAdjustmentLayerOrThrow();
      void applyHsl({
        red_hue: clampHslWheelValue(
          shortestAngleDelta(HSL_WHEEL_BASE_ANGLES.red, redPoint.angle) / 180,
        ),
        red_sat: clampHslWheelValue(redPoint.radius - 1),
        green_hue: clampHslWheelValue(
          shortestAngleDelta(HSL_WHEEL_BASE_ANGLES.green, greenPoint.angle) / 180,
        ),
        green_sat: clampHslWheelValue(greenPoint.radius - 1),
        blue_hue: clampHslWheelValue(
          shortestAngleDelta(HSL_WHEEL_BASE_ANGLES.blue, bluePoint.angle) / 180,
        ),
        blue_sat: clampHslWheelValue(bluePoint.radius - 1),
      });
    };
    const resetHueWheelPoint = (id: number) => {
      selectedAdjustmentLayerOrThrow();
      if (id === 0) {
        void applyHsl({ red_hue: 0, red_sat: 0 });
        return;
      }
      if (id === 1) {
        void applyHsl({ green_hue: 0, green_sat: 0 });
        return;
      }
      if (id === 2) {
        void applyHsl({ blue_hue: 0, blue_sat: 0 });
        return;
      }
      throw new Error(`unknown hue wheel point ${id}`);
    };
    const hue = () => {
      const t = hslTab(),
        h = hsl();
      return t === "red" ? h.red_hue : t === "green" ? h.green_hue : h.blue_hue;
    };
    const sat = () => {
      const t = hslTab(),
        h = hsl();
      return t === "red" ? h.red_sat : t === "green" ? h.green_sat : h.blue_sat;
    };
    const lum = () => {
      const t = hslTab(),
        h = hsl();
      return t === "red" ? h.red_lum : t === "green" ? h.green_lum : h.blue_lum;
    };
    return (
      <div class="space-y-3xs">
        <div class="mobile-slider-fade flex gap-4xs">
          <div class="grid h-8 rounded-lg style-surface p-0.5 grid-cols-3 transition-opacity duration-150 flex-1">
            {(["red", "green", "blue"] as const).map((c) => (
              <Button
                type="button"
                onClick={() => setHslTab(c)}
                class={`rounded-md px-3xs type-control transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) ${
                  hslTab() === c
                    ? `style-surface-active ${HSL_TAB_STYLES[c].tabClass}`
                    : "style-text-muted hover:style-text-strong"
                }`}
              >
                {c}
              </Button>
            ))}
          </div>
          <div class="flex justify-end transition-opacity duration-150">
            <Button
              type="button"
              onClick={() =>
                setHslControlMode((mode) => (mode === "scope" ? "sliders" : "scope"))
              }
              aria-pressed={hslControlMode() === "scope"}
              title={
                hslControlMode() === "scope" ? "Show HSL sliders" : "Show vectorscope"
              }
              class={`flex h-8 w-8 items-center justify-center rounded-md transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) ${
                hslControlMode() === "scope"
                  ? "style-surface-active style-text-strong"
                  : "style-surface style-text-muted hover:style-text-strong"
              }`}
            >
              <span
                class="flex h-4 w-4 items-center justify-center [&>svg]:h-4 [&>svg]:w-4"
                innerHTML={VECTORSCOPE_TOGGLE_SVG}
              />
            </Button>
          </div>
        </div>
        <Show
          when={hslControlMode() === "scope"}
          fallback={
            <>
              <Slider
                label="Hue"
                icon={hslSvg}
                value={hue()}
                defaultValue={0}
                min={-1}
                max={1}
                step={0.01}
                accentColor={accentColor()}
                onChange={(v) => {
                  selectedAdjustmentLayerOrThrow();
                  void applyHsl(
                    hslTab() === "red"
                      ? { red_hue: v }
                      : hslTab() === "green"
                        ? { green_hue: v }
                        : { blue_hue: v },
                  );
                }}
              />
              <Slider
                label="Saturation"
                icon={dropletSvg}
                value={sat()}
                defaultValue={0}
                min={-1}
                max={1}
                step={0.01}
                accentColor={accentColor()}
                onChange={(v) => {
                  selectedAdjustmentLayerOrThrow();
                  void applyHsl(
                    hslTab() === "red"
                      ? { red_sat: v }
                      : hslTab() === "green"
                        ? { green_sat: v }
                        : { blue_sat: v },
                  );
                }}
              />
            </>
          }
        >
          <div class="pl-s">
            <VectorScope
              activePointId={activePointId()}
              onChange={applyHueWheel}
              onResetPoint={resetHueWheelPoint}
              points={huePoints()}
              scope={vectorScope()}
            />
          </div>
        </Show>
        <Slider
          label="Luminance"
          icon={toneSvg}
          value={lum()}
          defaultValue={0}
          min={-1}
          max={1}
          step={0.01}
          accentColor={accentColor()}
          onChange={(v) => {
            selectedAdjustmentLayerOrThrow();
            void applyHsl(
              hslTab() === "red"
                ? { red_lum: v }
                : hslTab() === "green"
                  ? { green_lum: v }
                  : { blue_lum: v },
            );
          }}
        />
      </div>
    );
  };

  const LightSliders: Component = () => (
    <>
      <Slider
        label="Exposure"
        icon={sparkSvg}
        value={tone().exposure}
        defaultValue={DEFAULT_TONE.exposure}
        min={-5}
        max={5}
        step={0.001}
        onChange={(v) => applyTone({ exposure: v })}
      />
      <Slider
        label="Gamma"
        icon={toneSvg}
        value={tone().gamma}
        defaultValue={DEFAULT_TONE.gamma}
        min={0}
        max={2}
        step={0.001}
        onChange={(v) => applyTone({ gamma: v })}
      />
      <Slider
        label="Contrast"
        icon={circleSvg}
        value={tone().contrast}
        defaultValue={DEFAULT_TONE.contrast}
        min={-1.0}
        max={1.0}
        step={0.001}
        onChange={(v) => applyTone({ contrast: v })}
      />
    </>
  );

  const LevelSliders: Component = () => (
    <>
      <Slider
        label="Blacks"
        icon={toneSvg}
        value={tone().blacks}
        defaultValue={DEFAULT_TONE.blacks}
        min={-0.1}
        max={0.1}
        step={0.001}
        onChange={(v) => applyTone({ blacks: v })}
      />
      <Slider
        label="Whites"
        icon={toneSvg}
        value={tone().whites}
        defaultValue={DEFAULT_TONE.whites}
        min={-0.1}
        max={0.1}
        step={0.001}
        onChange={(v) => applyTone({ whites: v })}
      />
    </>
  );

  const SaturationSliders: Component = () => (
    <>
      <Slider
        label="Saturation"
        icon={dropletSvg}
        value={color().saturation}
        defaultValue={DEFAULT_COLOR.saturation}
        valueLabel={valueLabel(color().saturation)}
        min={0}
        max={2}
        onChange={(v) => applyColor({ saturation: v })}
      />
      <Slider
        label="Vibrancy"
        icon={dropletSvg}
        value={color().vibrancy}
        defaultValue={DEFAULT_COLOR.vibrancy}
        valueLabel={valueLabel(color().vibrancy)}
        min={-1}
        max={1}
        onChange={(v) => applyColor({ vibrancy: v })}
      />
    </>
  );

  const ColorWheelControls: Component<{ zone: ColorZone }> = (props) => {
    const wheel = () => color()[props.zone];
    const setWheel = (patch: Partial<ColorWheelValues>) => {
      const next = { ...color() };
      next[props.zone] = { ...wheel(), ...patch };
      applyColor(next);
    };
    return (
      <div class="pt-4xs">
        <div class="relative flex h-6 items-center justify-center text-xs capitalize style-text-muted">
          {props.zone}
          <Button
            type="button"
            onClick={() => setWheel(DEFAULT_COLOR_WHEEL)}
            aria-label={`Reset ${props.zone}`}
            title={`Reset ${props.zone}`}
            class="absolute right-0 flex h-6 w-6 items-center justify-center rounded-md style-text-muted hover:style-text-strong"
          >
            <span class="flex h-3.5 w-3.5 [&>svg]:h-3.5 [&>svg]:w-3.5" innerHTML={RESET_SVG} />
          </Button>
        </div>
        <GradingWheel x={wheel().x} y={wheel().y} onPuck={(x, y) => setWheel({ x, y })} />
        <div class="grid grid-cols-2 gap-4xs">
          <Slider
            label="Exp"
            value={wheel().exposure}
            defaultValue={DEFAULT_COLOR_WHEEL.exposure}
            valueLabel={wheel().exposure.toFixed(2)}
            min={-2}
            max={2}
            onChange={(v) => setWheel({ exposure: v })}
          />
          <Slider
            label="Sat"
            value={wheel().saturation}
            defaultValue={DEFAULT_COLOR_WHEEL.saturation}
            valueLabel={wheel().saturation.toFixed(2)}
            min={0}
            max={2}
            onChange={(v) => setWheel({ saturation: v })}
          />
        </div>
      </div>
    );
  };

  const ColorWheelSection: Component = () => (
    <>
      {COLOR_ZONES.map((zone) => (
        <ColorWheelControls zone={zone} />
      ))}
    </>
  );

  const WhiteBalanceSliders: Component = () => (
    <>
      <div class="mobile-slider-fade mb-4xs flex justify-end transition-opacity duration-150">
        <Button
          type="button"
          onClick={() => {
            selectedAdjustmentLayerOrThrow();
            setWhiteBalancePickerLayerIdx((idx) =>
              idx === state.selectedLayerIdx ? null : state.selectedLayerIdx,
            );
          }}
          aria-pressed={whiteBalancePickerLayerIdx() === state.selectedLayerIdx}
          aria-label="Pick neutral white balance"
          title={
            whiteBalancePickerLayerIdx() === state.selectedLayerIdx
              ? "Cancel white balance picker"
              : "Pick neutral white balance"
          }
          class={`flex h-8 w-8 items-center justify-center rounded-md transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) ${
            whiteBalancePickerLayerIdx() === state.selectedLayerIdx
              ? "style-surface-active style-text-strong"
              : "style-surface style-text-muted hover:style-text-strong"
          }`}
        >
          <span
            class="flex h-4 w-4 items-center justify-center [&>svg]:h-4 [&>svg]:w-4"
            innerHTML={WHITE_BALANCE_PICKER_SVG}
          />
        </Button>
      </div>
      <Slider
        label="Temperature"
        icon={toneSvg}
        value={color().temperature}
        defaultValue={DEFAULT_COLOR.temperature}
        valueLabel={valueLabel(color().temperature)}
        min={-1}
        max={1}
        onChange={(v) => applyColor({ temperature: v })}
      />
      <Slider
        label="Tint"
        icon={toneSvg}
        value={color().tint}
        defaultValue={DEFAULT_COLOR.tint}
        valueLabel={valueLabel(color().tint)}
        min={-1}
        max={1}
        onChange={(v) => applyColor({ tint: v })}
      />
    </>
  );

  const GrainSliders: Component = () => (
    <>
      <Slider
        label="Grain"
        icon={grainSvg}
        value={grain().amount}
        defaultValue={DEFAULT_GRAIN.amount}
        valueLabel={valueLabel(grain().amount)}
        min={0}
        max={1}
        onChange={(v) => {
          selectedAdjustmentLayerOrThrow();
          void layers.applyEdit({
            layer_idx: state.selectedLayerIdx,
            op: "grain",
            grain_amount: v,
          });
        }}
      />
      <Slider
        label="Size"
        icon={grainSvg}
        value={grain().size ?? DEFAULT_GRAIN.size}
        defaultValue={DEFAULT_GRAIN.size}
        valueLabel={`${(grain().size ?? DEFAULT_GRAIN.size).toFixed(1)}`}
        min={1}
        max={8}
        step={0.01}
        onChange={(v) => {
          selectedAdjustmentLayerOrThrow();
          void layers.applyEdit({
            layer_idx: state.selectedLayerIdx,
            op: "grain",
            grain_size: v,
          });
        }}
      />
    </>
  );

  const VignetteSlider: Component = () => (
    <Slider
      label="Vignette"
      icon={circleSvg}
      value={vignette().amount}
      defaultValue={DEFAULT_VIGNETTE.amount}
      valueLabel={valueLabel(vignette().amount)}
      min={0}
      max={1}
      onChange={(v) => {
        selectedAdjustmentLayerOrThrow();
        void layers.applyEdit({
          layer_idx: state.selectedLayerIdx,
          op: "vignette",
          vignette_amount: v,
        });
      }}
    />
  );

  const GlowSlider: Component = () => (
    <Slider
      label="Glow"
      icon={sparkSvg}
      value={glow().amount}
      defaultValue={DEFAULT_GLOW.amount}
      valueLabel={valueLabel(glow().amount)}
      min={0}
      max={1}
      onChange={(v) => {
        selectedAdjustmentLayerOrThrow();
        void layers.applyEdit({
          layer_idx: state.selectedLayerIdx,
          op: "glow",
          glow_amount: v,
        });
      }}
    />
  );

  const SharpenSlider: Component = () => (
    <Slider
      label="Sharpen"
      icon={dropletSvg}
      value={sharpen().amount}
      defaultValue={DEFAULT_SHARPEN.amount}
      valueLabel={valueLabel(sharpen().amount)}
      min={0}
      max={1}
      onChange={(v) => {
        selectedAdjustmentLayerOrThrow();
        void layers.applyEdit({
          layer_idx: state.selectedLayerIdx,
          op: "sharpen",
          sharpen_amount: v,
        });
      }}
    />
  );

  const DenoiseSliders: Component = () => (
    <>
      <Slider
        label="Luminance"
        icon={denoiseSvg}
        value={denoise().luma_strength}
        defaultValue={DEFAULT_DENOISE.luma_strength}
        valueLabel={valueLabel(denoise().luma_strength)}
        min={0}
        max={1}
        onChange={(v) => {
          selectedAdjustmentLayerOrThrow();
          void layers.applyEdit({
            layer_idx: state.selectedLayerIdx,
            op: "denoise",
            denoise_luma_strength: v,
            denoise_chroma_strength: denoise().chroma_strength,
            denoise_mode: denoise().mode,
          });
        }}
      />
      <Slider
        label="Color"
        icon={denoiseSvg}
        value={denoise().chroma_strength}
        defaultValue={DEFAULT_DENOISE.chroma_strength}
        valueLabel={valueLabel(denoise().chroma_strength)}
        min={0}
        max={1}
        onChange={(v) => {
          selectedAdjustmentLayerOrThrow();
          void layers.applyEdit({
            layer_idx: state.selectedLayerIdx,
            op: "denoise",
            denoise_luma_strength: denoise().luma_strength,
            denoise_chroma_strength: v,
            denoise_mode: denoise().mode,
          });
        }}
      />
    </>
  );

  const adjustmentLayers = () =>
    state.layers
      .map((layer, idx) => ({ layer, idx }))
      .filter(({ layer }) => layer.kind === "adjustment");

  const resolvedLayerFocus = (idx: number): MobileLayerFocus =>
    idx === state.selectedLayerIdx && pendingAddedLayerFocus() !== null
      ? pendingAddedLayerFocus()!
      : (layerFocusOverrides().get(idx) ?? inferFocus(state.layers[idx]));

  const selectedFocus = (): MobileLayerFocus =>
    resolvedLayerFocus(state.selectedLayerIdx);

  const selectedFrameAspectRatio = () =>
    resolveCropAspectRatio(
      cropAspectRatioPreset(),
      state.canvasWidth,
      state.canvasHeight,
    );
  const imageDetails = () => {
    const artboard = selectedArtboard();
    if (!artboard) {
      throw new Error("image details require a selected artboard");
    }
    const source = imageSourceDetail(artboard.source);
    const date = formatImageDate(source.date ?? artboard.activeMediaModifiedAt);
    return {
      ...source,
      date,
      size: formatFileSize(source.size),
      dimensions: `${artboard.width} × ${artboard.height}`,
      bitDepth: artboard.sourceBitDepth,
      colorSpace: state.previewDisplayColorSpace,
      fingerprint: artboard.activeFingerprint,
      rating: formatRating(artboard.activeMediaRating),
    };
  };

  const channelToHex = (value: number) =>
    Math.round(Math.min(Math.max(value, 0), 1) * 255)
      .toString(16)
      .padStart(2, "0");
  const backgroundColorToHex = (color: ArtboardBackgroundColor | null) => {
    const [red, green, blue] = color ?? [1, 1, 1, 1];
    return `#${channelToHex(red)}${channelToHex(green)}${channelToHex(blue)}`;
  };
  const hexToBackgroundColor = (hex: string): ArtboardBackgroundColor | null => {
    const match = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
    if (!match) {
      return null;
    }
    const value = match[1];
    return [
      Number.parseInt(value.slice(0, 2), 16) / 255,
      Number.parseInt(value.slice(2, 4), 16) / 255,
      Number.parseInt(value.slice(4, 6), 16) / 255,
      1,
    ];
  };
  const commitBackgroundColor = (hex: string) => {
    const color = hexToBackgroundColor(hex);
    if (!color) {
      return;
    }
    void layers.setArtboardBackground(color);
  };
  const toggleTransparentBackground = (transparent: boolean) => {
    void layers.setArtboardBackground(
      transparent ? null : (selectedArtboard()?.backgroundColor ?? [1, 1, 1, 1]),
    );
  };

  const setFrameField = (field: "x" | "y" | "width" | "height", value: number) => {
    if (!Number.isFinite(value)) {
      throw new Error(`frame ${field} must be a finite number`);
    }
    const frame = getSelectedFrame();
    const rounded = Math.round(value);
    const next: FrameRect = { ...frame };
    if (field === "x" || field === "y") {
      next[field] = rounded;
    } else {
      next[field] = Math.max(1, rounded);
      const aspectRatio = selectedFrameAspectRatio();
      if (aspectRatio) {
        if (field === "width") {
          next.height = Math.max(1, Math.round(next.width / aspectRatio));
        } else {
          next.width = Math.max(1, Math.round(next.height * aspectRatio));
        }
      }
    }
    void layers.setFrame(next);
  };
  const applyFrameAspectRatioPreset = (preset: CropAspectRatioPreset) => {
    setCropAspectRatioPreset(preset);
    const ratio = resolveCropAspectRatio(preset, state.canvasWidth, state.canvasHeight);
    if (!ratio) {
      return;
    }
    void layers.setFrame(fitFrameToAspectRatio(getSelectedFrame(), ratio));
  };

  const handleAddLayer = async (focus: MobileLayerFocus) => {
    setIsPickerOpen(false);
    setPendingAddedLayerFocus(focus);
    try {
      const newIdx =
        focus === "curves"
          ? await layers.addLayer("curves", state.layers.length)
          : focus === "ls_curve"
            ? await layers.addLayer("ls_curve", state.layers.length)
            : await layers.addLayer("adjustment", state.layers.length);
      setLayerFocusOverrides((prev) => new Map(prev).set(newIdx, focus));
      layers.select(newIdx);
      setIsDrawerOpen(true);
    } finally {
      setPendingAddedLayerFocus(null);
    }
  };

  const handleRemoveMask = async (idx: number) => {
    await layers.removeMask(idx);
  };

  const handleDeleteSelectedLayer = async () => {
    if (state.selectedLayerIdx < 0) {
      throw new Error("cannot delete without a selected layer");
    }
    if (state.layers[state.selectedLayerIdx]?.kind === "image") {
      throw new Error("cannot delete the image layer");
    }
    await layers.deleteLayer(state.selectedLayerIdx);
  };

  const topLayerInsertPosition = () => state.layers.length;

  const withPresetBusy = async (fn: () => Promise<void>) => {
    setIsPresetBusy(true);
    try {
      await fn();
    } catch (error) {
      setPresetStatus(toErrorMessage(error));
    } finally {
      setIsPresetBusy(false);
    }
  };

  const formatSnapshotDate = (createdAt: number) => new Date(createdAt).toLocaleString();

  createEffect(
    on(
      () => state.layers.length,
      () => {
        const idx = editingLayerIdx();
        if (idx === null) {
          return;
        }
        if (idx < state.layers.length) {
          return;
        }
        setEditingLayerIdx(null);
        setEditingLayerName("");
      },
    ),
  );

  // Safety refresh when the inspector mounts; resource subscriptions handle
  // subsequent preset/snapshot updates.
  createEffect(() => {
    void Promise.all([refetchPresets(), refetchSnapshots()]).catch((error) =>
      setPresetStatus(toErrorMessage(error)),
    );
  });

  const nextPresetName = () => {
    const existing = new Set(presets().map((p) => p.name));
    let idx = existing.size + 1;
    while (existing.has(`Preset ${idx}`)) idx++;
    return `Preset ${idx}`;
  };

  const handleSavePreset = async () => {
    const name = nextPresetName();
    await withPresetBusy(async () => {
      await savePreset(name);
      setEditingPresetName(name);
      setEditingPresetValue(name);
    });
  };

  const handleDeletePreset = async (name: string) => {
    await withPresetBusy(async () => {
      await deletePreset(name);
    });
  };

  const handleLoadPreset = async (name: string) => {
    await withPresetBusy(async () => {
      await layers.loadPreset(name);
      setPresetStatus(`Loaded ${name}`);
      await refetchSnapshots();
    });
  };

  const handleRenamePreset = async (oldName: string, newName: string) => {
    const trimmed = newName.trim();
    if (!trimmed || trimmed === oldName) {
      setEditingPresetName(null);
      return;
    }
    await withPresetBusy(async () => {
      await renamePreset(oldName, trimmed);
    });
    setEditingPresetName(null);
  };

  const handleLoadSnapshot = async (id: string) => {
    await withPresetBusy(async () => {
      await layers.loadSnapshot(id);
      setPresetStatus(`Loaded snapshot`);
      await refetchSnapshots();
    });
  };

  const handleSaveSnapshot = async () => {
    await withPresetBusy(async () => {
      await saveSnapshot();
      setPresetStatus(`Saved snapshot`);
    });
  };

  const MobileLayerBody: Component = () => {
    return (
      <Switch>
        <Match when={selectedFocus() === "light"}>
          <LightSliders />
        </Match>
        <Match when={selectedFocus() === "levels"}>
          <LevelSliders />
        </Match>
        <Match when={selectedFocus() === "color"}>
          <SaturationSliders />
        </Match>
        <Match when={selectedFocus() === "color_wheels"}>
          <ColorWheelSection />
        </Match>
        <Match when={selectedFocus() === "wb"}>
          <WhiteBalanceSliders />
        </Match>
        <Match when={selectedFocus() === "curves"}>
          <CurvesEditor
            curvePointCache={curvePointCache}
            defaultCurvePoints={defaultCurvePoints}
            onApplyCurves={applyCurves}
            parameterRowClass="grid grid-cols-[16px_minmax(0,1fr)_56px] gap-x-4xs gap-y-0.5 py-0.5"
          />
        </Match>
        <Match when={selectedFocus() === "ls_curve"}>
          <LsCurveEditor
            lsCurvePointCache={lsCurvePointCache}
            defaultLsCurvePoints={defaultLsCurvePoints}
            onApplyLsCurve={applyLsCurve}
            parameterRowClass="grid grid-cols-[16px_minmax(0,1fr)_56px] gap-x-4xs gap-y-0.5 py-0.5"
          />
        </Match>
        <Match when={selectedFocus() === "grain"}>
          <GrainSliders />
        </Match>
        <Match when={selectedFocus() === "glow"}>
          <GlowSlider />
        </Match>
        <Match when={selectedFocus() === "vignette"}>
          <VignetteSlider />
        </Match>
        <Match when={selectedFocus() === "sharpen"}>
          <SharpenSlider />
        </Match>
        <Match when={selectedFocus() === "hsl"}>
          <HslSection />
        </Match>
        <Match when={selectedFocus() === "denoise"}>
          <DenoiseSliders />
        </Match>
      </Switch>
    );
  };

  const startInlineLayerRename = (idx: number) => {
    const layer = state.layers[idx];
    if (!layer) {
      throw new Error("cannot rename a missing layer");
    }
    layers.select(idx);
    setEditingLayerIdx(idx);
    setEditingLayerName(layer.name ?? "");
  };

  const cancelInlineLayerRename = () => {
    setEditingLayerIdx(null);
    setEditingLayerName("");
  };

  const commitInlineLayerRename = async () => {
    const idx = editingLayerIdx();
    if (idx === null) {
      return;
    }
    const layer = state.layers[idx];
    const nextName = editingLayerName().trim();
    const normalizedName = nextName.length > 0 ? nextName : null;
    cancelInlineLayerRename();
    if (!layer) {
      return;
    }
    if ((layer.name ?? null) === normalizedName) {
      return;
    }
    await layers.renameLayer(idx, normalizedName);
  };

  const ArtboardPanel: Component = () => {
    const frame = () => getSelectedFrame();

    return (
      <div class="flex flex-col gap-3xs px-4xs">
        <div class="grid grid-cols-[minmax(0,1fr)_auto] gap-x-4xs gap-y-0.5 py-0">
          <span class="self-center type-body style-text-strong">
            Artboard
          </span>
          <span class="self-center text-right type-value style-text-muted">
            {frame().width} × {frame().height}
          </span>
        </div>
        <label class="flex flex-col gap-5xs">
          <span class="type-caption style-text opacity-70">Aspect Ratio</span>
          <select
            value={cropAspectRatioPreset()}
            onChange={(event) =>
              applyFrameAspectRatioPreset(
                event.currentTarget.value as CropAspectRatioPreset,
              )
            }
            class="h-8 w-full rounded-sm border border-(--style-surface-backdrop) style-surface-input px-4xs type-label style-text outline-none transition-colors placeholder:style-text-faint focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-45"
          >
            <For each={CROP_ASPECT_RATIO_OPTIONS}>
              {(option) => <option value={option.value}>{option.label}</option>}
            </For>
          </select>
        </label>
        <div class="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-4xs">
          <div class="min-w-0">
            <div class="type-caption style-text opacity-70">Background</div>
            <label class="mt-5xs flex items-center gap-4xs type-label style-text-muted">
              <input
                type="checkbox"
                checked={
                  selectedArtboard()?.backgroundColor === null ||
                  selectedArtboard()?.backgroundColor === undefined
                }
                onChange={(event) =>
                  toggleTransparentBackground(event.currentTarget.checked)
                }
                class="h-3.5 w-3.5 accent-(--style-border-active)"
              />
              Transparent
            </label>
          </div>
          <input
            type="color"
            value={backgroundColorToHex(selectedArtboard()?.backgroundColor ?? null)}
            onInput={(event) => commitBackgroundColor(event.currentTarget.value)}
            class="h-8 w-8 cursor-pointer rounded-sm border border-(--style-surface-backdrop) style-surface-input p-0 outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active)"
            aria-label="Artboard background color"
          />
        </div>
        <div class="grid grid-cols-2 gap-4xs">
          {(["x", "y", "width", "height"] as const).map((field) => (
            <label class="flex flex-col gap-5xs">
              <span class="type-caption style-text opacity-70">{field}</span>
              <input
                type="number"
                value={frame()[field]}
                step="1"
                onInput={(event) =>
                  setFrameField(field, event.currentTarget.valueAsNumber)
                }
                class="h-8 w-full rounded-sm border border-(--style-surface-backdrop) style-surface-input px-4xs type-label style-text outline-none transition-colors placeholder:style-text-faint focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-45"
              />
            </label>
          ))}
        </div>
        <div class="flex flex-wrap gap-4xs">
          <Button
            type="button"
            onClick={() =>
              void layers.setFrame({
                x: 0,
                y: 0,
                width: state.canvasWidth,
                height: state.canvasHeight,
              })
            }
            class="h-8 rounded-md border style-border style-surface px-3xs type-control style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40"
          >
            Reset to image
          </Button>
        </div>
      </div>
    );
  };

  const IDENTITY_TRANSFORM: ImageTransformValues = {
    tx: 0,
    ty: 0,
    scale_x: 1,
    scale_y: 1,
    rotation: 0,
  };

  const ImageTransformPanel: Component = () => {
    const idx = () => state.selectedLayerIdx;
    const transform = (): ImageTransformValues =>
      state.layers[idx()]?.transform ?? IDENTITY_TRANSFORM;
    const commit = (field: keyof ImageTransformValues, value: number) => {
      if (!Number.isFinite(value)) {
        return;
      }
      void layers.setImageTransform(idx(), { ...transform(), [field]: value });
    };
    const numericFields: readonly {
      field: "tx" | "ty" | "scale_x" | "scale_y";
      label: string;
      step: string;
    }[] = [
      { field: "tx", label: "Position X", step: "1" },
      { field: "ty", label: "Position Y", step: "1" },
      { field: "scale_x", label: "Scale X", step: "0.01" },
      { field: "scale_y", label: "Scale Y", step: "0.01" },
    ];
    return (
      <div class="flex flex-col gap-3xs px-4xs">
        <div class="grid grid-cols-2 gap-4xs">
          <For each={numericFields}>
            {(spec) => (
              <label class="flex flex-col gap-5xs">
                <span class="type-caption style-text opacity-70">
                  {spec.label}
                </span>
                <input
                  type="number"
                  value={transform()[spec.field]}
                  step={spec.step}
                  onInput={(event) =>
                    commit(spec.field, event.currentTarget.valueAsNumber)
                  }
                  class="h-8 w-full rounded-sm border border-(--style-surface-backdrop) style-surface-input px-4xs type-label style-text outline-none transition-colors placeholder:style-text-faint focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-45"
                />
              </label>
            )}
          </For>
          <label class="col-span-2 flex flex-col gap-5xs">
            <span class="type-caption style-text opacity-70">Rotation</span>
            <input
              type="number"
              value={Math.round(((transform().rotation * 180) / Math.PI) * 10) / 10}
              step="0.5"
              onInput={(event) =>
                commit("rotation", (event.currentTarget.valueAsNumber * Math.PI) / 180)
              }
              class="h-8 w-full rounded-sm border border-(--style-surface-backdrop) style-surface-input px-4xs type-label style-text outline-none transition-colors placeholder:style-text-faint focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-45"
            />
          </label>
        </div>
      </div>
    );
  };

  const ImageInfoPanel: Component = () => {
    const details = () => imageDetails();
    return (
      <div class="flex flex-col gap-2xs pt-5xs">
        <SectionHeader title="Image" />
        <div class="flex flex-col gap-4xs px-4xs">
          {(
            [
              { label: "Filename", value: details().filename },
              { label: "Date", value: details().date },
              { label: "Location", value: details().location },
              { label: "Source", value: details().source },
              { label: "Type", value: details().fileType },
              { label: "Size", value: details().size },
              { label: "Dimensions", value: details().dimensions },
              { label: "Bit Depth", value: details().bitDepth },
              { label: "Color Space", value: details().colorSpace },
              { label: "Fingerprint", value: details().fingerprint },
              { label: "Rating", value: details().rating },
            ] as const
          )
            .filter((item) => item.value !== null && item.value !== "")
            .map((item) => (
              <div class="grid grid-cols-[72px_minmax(0,1fr)] gap-3xs py-5xs">
                <div class="type-caption style-text opacity-70">{item.label}</div>
                <div class="min-w-0 break-words type-label style-text-strong">
                  {item.value}
                </div>
              </div>
            ))}
        </div>
      </div>
    );
  };

  const PresetsPanel: Component = () => (
    <div class="flex flex-col gap-2xs px-3xs pt-1.5">
      <section class="flex flex-col gap-4xs">
        <div class="flex items-center justify-between gap-4xs style-surface-input px-3xs py-1.5">
          <div class="flex min-w-0 items-center gap-4xs">
            <div class="type-body style-text">Presets</div>
            <Show when={presets().length > 0}>
              <div class="type-value style-text-muted">
                {presets().length}
              </div>
            </Show>
          </div>
          <Button
            type="button"
            disabled={isPresetBusy() || state.canvasWidth <= 0}
            onClick={() => void handleSavePreset()}
            class="h-6 shrink-0 rounded-xs border style-border style-surface px-4xs type-control-xs style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40"
          >
            Save
          </Button>
        </div>
        <Show when={presetStatus()}>
          {(status) => (
            <div class="rounded-4xs style-surface-subtle px-4xs py-4xs type-label style-text-muted shadow-inset-border-subtle">
              {status()}
            </div>
          )}
        </Show>
        <Show
          when={presets().length > 0}
          fallback={<EmptyState>No presets saved yet.</EmptyState>}
        >
          <div class="flex flex-col gap-5xs">
            {presets().map((preset) => (
              <div class="flex min-h-8 items-center gap-4xs rounded-xs style-surface-item px-4xs py-1.5">
                <div class="min-w-0 flex-1">
                  <Show
                    when={editingPresetName() === preset.name}
                    fallback={
                      <div
                        class="truncate type-label style-text-strong cursor-default opacity-80"
                        onDblClick={() => {
                          if (preset.read_only) return;
                          setEditingPresetName(preset.name);
                          setEditingPresetValue(preset.name);
                        }}
                      >
                        {preset.name}
                      </div>
                    }
                  >
                    <input
                      ref={(el) =>
                        requestAnimationFrame(() => {
                          el.focus();
                          el.select();
                        })
                      }
                      type="text"
                      value={editingPresetValue()}
                      onInput={(e) => setEditingPresetValue(e.currentTarget.value)}
                      onBlur={() =>
                        void handleRenamePreset(preset.name, editingPresetValue())
                      }
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.currentTarget.blur();
                        } else if (e.key === "Escape") {
                          setEditingPresetName(null);
                        }
                      }}
                      class="min-w-0 h-8 w-full rounded-sm border border-(--style-surface-backdrop) style-surface-input px-4xs type-label style-text outline-none transition-colors placeholder:style-text-faint focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-45"
                    />
                  </Show>
                </div>
                <Button
                  type="button"
                  disabled={isPresetBusy() || state.canvasWidth <= 0}
                  onClick={() => void handleLoadPreset(preset.name)}
                  class="shrink-0 h-6 rounded-xs border style-border style-surface px-4xs type-control-xs style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40"
                >
                  Load
                </Button>
                <Button
                  type="button"
                  onClick={() => void handleDeletePreset(preset.name)}
                  disabled={isPresetBusy() || preset.read_only}
                  class="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-xs border style-border style-surface style-text-faint transition-colors hover:border-(--style-border-danger) hover:text-(--style-text-danger) focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40"
                  title="Delete preset"
                >
                  <span
                    class="flex h-3 w-3 items-center justify-center [&>svg]:h-3 [&>svg]:w-3"
                    innerHTML={trashSvg}
                  />
                </Button>
              </div>
            ))}
          </div>
        </Show>
      </section>
      <section class="flex flex-col gap-3xs">
        <div class="flex items-center justify-between gap-3xs">
          <SectionHeader
            title="Image Snapshots"
            detail={snapshots().length > 0 ? () => `${snapshots().length}` : undefined}
          />
          <Button
            type="button"
            disabled={isPresetBusy() || state.canvasWidth <= 0}
            onClick={() => void handleSaveSnapshot()}
            class="h-8 rounded-md border style-border style-surface px-3xs type-control style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40"
          >
            Save
          </Button>
        </div>
        <Show
          when={snapshots().length > 0}
          fallback={<EmptyState>No snapshots yet.</EmptyState>}
        >
          <div class="flex flex-col gap-5xs">
            {snapshots().map((snapshot) => (
              <div class="flex min-h-8 items-center gap-4xs rounded-xs style-surface-item px-4xs py-1.5">
                <div class="min-w-0 flex-1">
                  <div class="truncate type-label style-text-strong opacity-80">
                    {`Version ${snapshot.display_index}`}
                  </div>
                  <div class="type-label style-text-faint">
                    {formatSnapshotDate(snapshot.created_at)}
                  </div>
                </div>
                <Show when={snapshot.is_current}>
                  <div class="type-control style-text-muted">
                    Current
                  </div>
                </Show>
                <Button
                  type="button"
                  disabled={
                    isPresetBusy() || state.canvasWidth <= 0 || snapshot.is_current
                  }
                  onClick={() => void handleLoadSnapshot(snapshot.id)}
                  class="shrink-0 h-6 rounded-xs border style-border style-surface px-4xs type-control-xs style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40"
                >
                  Load
                </Button>
              </div>
            ))}
          </div>
        </Show>
      </section>
    </div>
  );

  /** Header of the group layer `idx` belongs to. */
  const groupOf = (idx: number): LayerInfo | null => {
    if (!state.layers[idx]?.grouped) return null;
    for (let j = idx + 1; j < state.layers.length; j += 1) {
      if (state.layers[j].kind === "group") return state.layers[j];
    }
    throw new Error("a grouped layer sits below its group header");
  };

  /** Group / ungroup offered for the selected layer. */
  const selectedGroupAction = () => {
    const idx = state.selectedLayerIdx;
    const layer = state.layers[idx];
    if (!layer || layer.kind === "image") return null;
    if (layer.kind === "group") return { kind: "ungroup" as const, idx };
    return layer.grouped ? null : { kind: "group" as const, idx };
  };

  const DesktopLayerList: Component = () => (
    <div class="mobile-slider-fade flex flex-col gap-5xs transition-opacity duration-150">
      <div
        ref={desktopLayerListRef}
        class="relative flex flex-col gap-5xs rounded-sm px-4xs pt-4xs"
      >
        <div
          class="pointer-events-none absolute inset-x-0 top-0 z-10 h-0.5 -translate-y-1/2 rounded-full bg-(--style-text)"
          style={getDesktopDropCursorStyle()}
        />
        <Button
          type="button"
          onClick={() => void layers.addLayer("adjustment", topLayerInsertPosition())}
          class="grid h-7 grid-cols-[0px_16px_16px_minmax(0,1fr)_24px_20px] items-center gap-2.5 rounded-4xs px-4xs text-left type-body style-text-faint transition-colors hover:style-surface-subtle hover:style-text-muted focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active)"
        >
          <span />
          <span class="inline-flex h-4 w-4 items-center justify-center type-body leading-none style-text-faint">
            +
          </span>
          <span
            class="inline-flex h-4 w-4 items-center justify-center style-text-faint [&>svg]:h-4 [&>svg]:w-4"
            innerHTML={sparkSvg}
          />
          <span>Add Adjustment</span>
          <span />
          <span />
        </Button>
        <Show when={selectedGroupAction()}>
          {(action) => (
            <Button
              type="button"
              onClick={() =>
                void (action().kind === "ungroup"
                  ? layers.ungroup(action().idx)
                  : layers.groupLayer(action().idx))
              }
              class="grid h-7 grid-cols-[0px_16px_16px_minmax(0,1fr)_24px_20px] items-center gap-2.5 rounded-4xs px-4xs text-left type-body style-text-faint transition-colors hover:style-surface-subtle hover:style-text-muted focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active)"
            >
              <span />
              <span />
              <span class="inline-block h-3.5 w-3.5 rounded-sm border style-border" />
              <span>{action().kind === "ungroup" ? "Ungroup" : "Group Layer"}</span>
              <span />
              <span />
            </Button>
          )}
        </Show>
        {[...state.layers].reverse().map((layer, reverseIdx) => {
          const realIdx = state.layers.length - 1 - reverseIdx;
          const group = () => groupOf(realIdx);
          return (
            <Show when={!group()?.collapsed}>
              <div
                data-layer-idx={realIdx}
                style={layer.grouped ? { "margin-left": "16px" } : undefined}
                class={`grid h-8 grid-cols-[16px_16px_16px_minmax(0,1fr)_24px_20px] items-center gap-2.5 rounded-4xs px-4xs ${
                  group() && !group()?.visible ? "opacity-50" : ""
                } ${
                  state.selectedLayerIdx === realIdx &&
                  state.selectedLayerPart === "layer"
                    ? "style-surface-item style-text shadow-inset-border-active"
                    : "bg-transparent style-text-muted hover:style-surface-subtle"
                } ${draggedLayerIdx() === realIdx ? "opacity-45" : ""}`}
              >
                <Show when={layer.kind !== "image"} fallback={<span />}>
                  <Button
                    type="button"
                    onPointerDown={(event) => startDesktopLayerDrag(event, realIdx)}
                    class="inline-flex h-4 w-4 cursor-grab items-center justify-center style-text-faint transition-colors hover:style-text-muted focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) active:cursor-grabbing"
                    title="Reorder layer"
                  >
                    <span class="grid grid-cols-2 gap-[2px]">
                      <span class="h-0.5 w-0.5 rounded-full bg-current" />
                      <span class="h-0.5 w-0.5 rounded-full bg-current" />
                      <span class="h-0.5 w-0.5 rounded-full bg-current" />
                      <span class="h-0.5 w-0.5 rounded-full bg-current" />
                      <span class="h-0.5 w-0.5 rounded-full bg-current" />
                      <span class="h-0.5 w-0.5 rounded-full bg-current" />
                    </span>
                  </Button>
                </Show>
                <Show when={layer.kind !== "image"} fallback={<span />}>
                  <button
                    type="button"
                    class={`inline-flex h-4 w-4 items-center justify-center text-xs leading-none transition-colors ${
                      layer.visible ? "style-text" : "style-text-faint"
                    }`}
                    onPointerDown={(event) => event.stopPropagation()}
                    onClick={(event) => {
                      event.stopPropagation();
                      void layers.setVisible(realIdx, !layer.visible);
                    }}
                  >
                    {layer.visible ? "●" : "○"}
                  </button>
                </Show>
                <Show when={layer.kind === "group"} fallback={<LayerTypeIcon layer={layer} />}>
                  <button
                    type="button"
                    class="inline-flex h-4 w-4 items-center justify-center text-xs leading-none style-text-faint transition-colors hover:style-text"
                    title={layer.collapsed ? "Expand group" : "Collapse group"}
                    onPointerDown={(event) => event.stopPropagation()}
                    onClick={(event) => {
                      event.stopPropagation();
                      void layers.setGroupCollapsed(realIdx, !layer.collapsed);
                    }}
                  >
                    {layer.collapsed ? "▸" : "▾"}
                  </button>
                </Show>
                <Show
                  when={editingLayerIdx() === realIdx}
                  fallback={
                    <Button
                      type="button"
                      onPointerDown={(event) => event.stopPropagation()}
                      onClick={() => layers.select(realIdx)}
                      onDblClick={(event) => {
                        event.stopPropagation();
                        startInlineLayerRename(realIdx);
                      }}
                      class="min-w-0 truncate py-5xs text-left type-label focus-visible:outline-none"
                    >
                      {getLayerDisplayName(layer)}
                    </Button>
                  }
                >
                  <input
                    ref={(input) => {
                      queueMicrotask(() => {
                        if (editingLayerIdx() !== realIdx) {
                          return;
                        }
                        input.focus();
                        input.select();
                      });
                    }}
                    type="text"
                    value={editingLayerName()}
                    placeholder={getLayerDefaultName(layer.kind)}
                    class="h-6 w-full rounded-sm border style-border-active style-surface-input px-1.5 type-label style-text outline-none"
                    onPointerDown={(event) => event.stopPropagation()}
                    onClick={(event) => event.stopPropagation()}
                    onDblClick={(event) => event.stopPropagation()}
                    onInput={(event) => setEditingLayerName(event.currentTarget.value)}
                    onBlur={() => void commitInlineLayerRename()}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        event.currentTarget.blur();
                        return;
                      }
                      if (event.key !== "Escape") {
                        return;
                      }
                      event.preventDefault();
                      cancelInlineLayerRename();
                    }}
                  />
                </Show>
                <span />
                <Show when={layer.kind !== "image"}>
                  <Button
                    type="button"
                    onPointerDown={(event) => event.stopPropagation()}
                    onClick={(event) => {
                      event.stopPropagation();
                      void layers.deleteLayer(realIdx);
                    }}
                    class="inline-flex h-4 w-4 items-center justify-center style-text-faint transition-colors hover:style-text focus-visible:outline-none"
                    title="Delete layer"
                  >
                    <span
                      class="flex h-4 w-4 items-center justify-center [&>svg]:h-4 [&>svg]:w-4"
                      innerHTML={trashSvg}
                    />
                  </Button>
                </Show>
              </div>
              <Show when={layer.has_mask}>
                <div
                  style={layer.grouped ? { "margin-left": "42px" } : undefined}
                  class={`ml-6.5 grid h-7 grid-cols-[16px_16px_minmax(0,1fr)_24px_20px] items-center gap-2.5 rounded-4xs border style-border-subtle style-surface px-4xs type-body style-text-muted ${
                    state.selectedLayerIdx === realIdx &&
                    state.selectedLayerPart === "mask"
                      ? "style-border-active style-surface-active style-text"
                      : ""
                  }`}
                  onClick={() => layers.selectMask(realIdx)}
                >
                  <span class="relative h-full w-4">
                    <svg
                      viewBox="0 0 16 32"
                      class="absolute -top-3 left-0 h-8 w-4 overflow-visible text-(--style-border-active)"
                      fill="none"
                      stroke="currentColor"
                      stroke-width="1.5"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      aria-hidden="true"
                    >
                      <path d="M8 1v17c0 4 2 6 12 6" />
                      <path d="M17 21l3 3-3 3" />
                    </svg>
                  </span>
                  <span class="inline-flex h-4 w-4 items-center justify-center rounded-5xs border style-border bg-[linear-gradient(135deg,var(--style-surface-active),var(--style-surface-subtle))] type-micro uppercase style-text-faint">
                    M
                  </span>
                  <Button
                    type="button"
                    onClick={() => layers.selectMask(realIdx)}
                    class="min-w-0 truncate py-5xs text-left font-medium transition-colors hover:style-text focus-visible:outline-none"
                  >
                    {getLayerMaskDisplayName(layer)}
                  </Button>
                  <Button
                    type="button"
                    onPointerDown={(event) => event.stopPropagation()}
                    onClick={(event) => {
                      event.stopPropagation();
                      void layers.setMaskInverted(
                        realIdx,
                        !layer.mask_inverted,
                      );
                    }}
                    class={`inline-flex h-4 w-4 items-center justify-center transition-colors focus-visible:outline-none ${
                      layer.mask_inverted
                        ? "style-text"
                        : "style-text-faint hover:style-text"
                    }`}
                    title={
                      layer.mask_inverted
                        ? "Mask is inverted: show only the masked area"
                        : "Invert mask"
                    }
                    aria-pressed={layer.mask_inverted === true}
                  >
                    <svg
                      viewBox="0 0 24 24"
                      class="h-4 w-4"
                      fill="none"
                      stroke="currentColor"
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      stroke-width="1.8"
                      aria-hidden="true"
                    >
                      <rect x="4" y="4" width="16" height="16" rx="2" />
                      <path
                        d="M4 20 20 4v14a2 2 0 0 1-2 2H4Z"
                        fill="currentColor"
                        stroke="none"
                      />
                    </svg>
                  </Button>
                  <Button
                    type="button"
                    onPointerDown={(event) => event.stopPropagation()}
                    onClick={(event) => {
                      event.stopPropagation();
                      void handleRemoveMask(realIdx);
                    }}
                    class="inline-flex h-4 w-4 items-center justify-center style-text-faint transition-colors hover:text-(--style-text-danger) focus-visible:outline-none"
                    title="Remove mask"
                  >
                    <span class="h-4 w-4" innerHTML={trashSvg} />
                  </Button>
                </div>
              </Show>
            </Show>
          );
        })}
      </div>
    </div>
  );

  const DesktopSelectedLayerPanel: Component = () => (
    <Show when={getSelectedArtboard()}>
      <Show
        when={selectedTextLayer()}
        fallback={
          <Show
            when={selectedAdjustmentLayer()}
            fallback={
              <Show when={selectedImageLayer()}>
                <ControlSection title="Artboard">
                  <ArtboardPanel />
                </ControlSection>
                <ControlSection title="Transform">
                  <ImageTransformPanel />
                </ControlSection>
                <ImageInfoPanel />
              </Show>
            }
          >
            <div class="flex flex-col gap-3xs pt-4xs">
              <ControlSection title="Light">
                <LightSliders />
                <CurvesEditor
                  curvePointCache={curvePointCache}
                  defaultCurvePoints={defaultCurvePoints}
                  onApplyCurves={applyCurves}
                  parameterRowClass="grid grid-cols-[16px_minmax(0,1fr)_56px] gap-x-4xs gap-y-0.5 py-0.5"
                />
                <LevelSliders />
              </ControlSection>
              <ControlSection title="Color">
                <WhiteBalanceSliders />
                <SaturationSliders />
                <LsCurveEditor
                  lsCurvePointCache={lsCurvePointCache}
                  defaultLsCurvePoints={defaultLsCurvePoints}
                  onApplyLsCurve={applyLsCurve}
                  parameterRowClass="grid grid-cols-[16px_minmax(0,1fr)_56px] gap-x-4xs gap-y-0.5 py-0.5"
                />
              </ControlSection>
              <ControlSection title="Color Wheels">
                <ColorWheelSection />
              </ControlSection>
              <ControlSection title="HSL Color Balance">
                <HslSection />
              </ControlSection>
              <ControlSection title="Effects">
                <GlowSlider />
                <VignetteSlider />
                <SharpenSlider />
                <GrainSliders />
              </ControlSection>
              <ControlSection title="Denoise">
                <DenoiseSliders />
              </ControlSection>
            </div>
          </Show>
        }
      >
        {(layer) => (
          <ControlSection title="Text">
            <TextLayerEditor layer={layer()} layerIdx={state.selectedLayerIdx} />
          </ControlSection>
        )}
      </Show>
    </Show>
  );

  const MobileSelectedLayerPanel: Component = () => (
    <Show
      when={state.selectedLayerIdx >= 0}
      fallback={<EmptyState>Open an image and select a layer to edit.</EmptyState>}
    >
      <div class="px-5xs flex flex-col gap-3xs">
        <Show
          when={selectedTextLayer()}
          fallback={
            <Show
              when={selectedAdjustmentLayer()}
              fallback={
                <Show when={selectedImageLayer()}>
                  <ArtboardPanel />
                  <ImageTransformPanel />
                  <ImageInfoPanel />
                </Show>
              }
            >
              <div>
                <MobileLayerBody />
              </div>
            </Show>
          }
        >
          {(layer) => (
            <TextLayerEditor layer={layer()} layerIdx={state.selectedLayerIdx} />
          )}
        </Show>
      </div>

      <Show when={selectedAdjustmentLayer()}>
        <div class="mobile-slider-fade mt-3xs flex flex-col gap-3xs border-t style-border pt-3xs transition-opacity duration-150">
          <Show when={isPickerOpen()}>
            <div class="flex gap-4xs overflow-x-auto">
              {ADD_LAYER_FOCI.map((focus) => (
                <Button
                  type="button"
                  onClick={() => void handleAddLayer(focus)}
                  class="flex min-w-[5.5rem] flex-shrink-0 flex-col items-center gap-5xs rounded-lg border style-border style-surface px-3xs py-4xs type-control-xs style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active)"
                >
                  <span class="[&>svg]:h-5 [&>svg]:w-5" innerHTML={focusGlyphs[focus]} />
                  <span>{focusLabels[focus]}</span>
                </Button>
              ))}
            </div>
          </Show>

          <div class="flex items-center gap-5xs overflow-x-auto">
            <div class="media-scroll min-w-0 flex-1 overflow-x-auto">
              <div class="flex items-center gap-5xs">
                {adjustmentLayers().map(({ idx }) => {
                  const focus = () => resolvedLayerFocus(idx);
                  const isActive = () => state.selectedLayerIdx === idx && isDrawerOpen();
                  return (
                    <Button
                      type="button"
                      onClick={() => {
                        layers.select(idx);
                        setIsDrawerOpen(true);
                        setIsPickerOpen(false);
                      }}
                      class={`flex min-w-[3.5rem] flex-col items-center gap-5xs px-4xs py-4xs type-control-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) ${
                        isActive() ? "style-text" : "style-text-muted"
                      }`}
                    >
                      <span
                        class="[&>svg]:h-5 [&>svg]:w-5"
                        innerHTML={focusGlyphs[focus()]}
                      />
                      <span>{focusLabels[focus()]}</span>
                    </Button>
                  );
                })}
              </div>
            </div>

            <div class="flex shrink-0 items-center gap-5xs">
              <Button
                type="button"
                onClick={() => setIsPickerOpen((v) => !v)}
                class={`flex min-w-[3.5rem] flex-col items-center gap-5xs px-4xs py-4xs type-control-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) min-w-[2.75rem] ${
                  isPickerOpen() ? "style-text" : "style-text-muted"
                }`}
              >
                <span class="flex h-5 w-5 items-center justify-center text-lg leading-none">
                  +
                </span>
                <span>Add</span>
              </Button>

              <Show
                when={
                  state.selectedLayerIdx >= 0 &&
                  state.layers[state.selectedLayerIdx]?.kind !== "image"
                }
              >
                <Button
                  type="button"
                  onClick={() => void handleDeleteSelectedLayer()}
                  class="flex min-w-[3.5rem] flex-col items-center gap-5xs px-4xs py-4xs type-control-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) min-w-[2.75rem] [&>svg]:h-5 [&>svg]:w-5"
                >
                  <span
                    class="flex h-5 w-5 items-center justify-center [&>svg]:h-5 [&>svg]:w-5"
                    innerHTML={trashSvg}
                  />
                  <span>Delete</span>
                </Button>
              </Show>
            </div>
          </div>
        </div>
      </Show>
    </Show>
  );

  return (
    <aside class="flex w-[350px] flex-none touch-compact:w-auto">
      <div class="flex mt-1 w-full h-full min-h-0 flex-col touch-compact:hidden rounded-sm style-surface-header">
        <div class="media-scroll min-h-0 flex-1 overflow-y-auto">
          <div class="flex flex-col gap-4xs px-4xs">
            <DesktopLayerList />
            <DesktopSelectedLayerPanel />
          </div>
        </div>
        <div
          class="flex min-h-[180px] flex-none flex-col border-t style-border"
          style={{ height: `${presetsPanelHeight()}px` }}
        >
          <button
            type="button"
            class="group flex h-3 flex-none cursor-ns-resize items-center justify-center focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active)"
            title="Resize presets"
            onPointerDown={startPresetsPanelResize}
          >
            <span class="h-0.5 w-10 rounded-full bg-(--style-border-active) opacity-60 transition-opacity group-hover:opacity-100" />
          </button>
          <div class="media-scroll min-h-0 flex-1 overflow-y-auto">
            <PresetsPanel />
          </div>
        </div>
      </div>

      {/* Touch compact: drawer overlay */}
      <div
        data-mobile-slider-active={isAdjustmentSliderActive() ? "true" : undefined}
        class={`mobile-slider-drawer fixed bottom-0 left-0 right-0 z-30 hidden border-t style-border style-surface-header transition-transform duration-300 ease-out touch-compact:block ${
          isDrawerOpen() ? "translate-y-0" : "translate-y-[calc(100%-4.5rem)]"
        }`}
      >
        <div
          class="mobile-slider-fade flex cursor-pointer flex-col items-center px-2xs pt-3xs pb-5xs transition-opacity duration-150"
          onClick={() => setIsDrawerOpen((v) => !v)}
        >
          <div class="mb-4xs h-1.5 w-14 rounded-full style-surface-active" />
        </div>

        <div class="px-2xs pt-3xs pb-4xs">
          <MobileSelectedLayerPanel />
        </div>

        <div class="mobile-slider-fade pb-[env(safe-area-inset-bottom)] transition-opacity duration-150"></div>
      </div>
    </aside>
  );
};
