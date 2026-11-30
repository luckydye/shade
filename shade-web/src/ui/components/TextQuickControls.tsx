import { type Component, createMemo, createSignal, For, Show } from "solid-js";
import type { TextAlignName, TextStyleValues } from "../types";
import { state } from "../utils/editor-store";
import { useFontList } from "../utils/use-font-list";
import { useLayerStack } from "../utils/use-layer-stack";
import "./FluidInput";
import "./TextQuickControls.css";

const WEIGHTS = [100, 200, 300, 400, 500, 600, 700, 800, 900];
const ALIGN_OPTIONS: TextAlignName[] = ["left", "center", "right", "justify"];
const MIN_SIZE = 1;
const MAX_SIZE = 2000;
const MAX_LINE_HEIGHT = 4;
const MIN_LETTER_SPACING = -100;
const MAX_LETTER_SPACING = 300;

type FluidInputElement = HTMLElement & {
  value: number;
  min: number;
  max: number;
  steps: number;
};

declare module "solid-js" {
  namespace JSX {
    interface IntrinsicElements {
      "fluid-input": JSX.HTMLAttributes<FluidInputElement> & {
        value?: number;
        min?: number;
        max?: number;
        steps?: number;
        suffix?: string;
      };
    }
  }
}

/** sRGB → linear (used when reading from a color input). Per IEC 61966-2-1. */
function srgbToLinear(c: number): number {
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

/** Linear → sRGB for display in a color input. */
function linearToSrgb(c: number): number {
  return c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1.0 / 2.4) - 0.055;
}

function colorArrayToHex(color: [number, number, number, number]): string {
  const r = Math.round(Math.max(0, Math.min(1, linearToSrgb(color[0]))) * 255);
  const g = Math.round(Math.max(0, Math.min(1, linearToSrgb(color[1]))) * 255);
  const b = Math.round(Math.max(0, Math.min(1, linearToSrgb(color[2]))) * 255);
  return `#${[r, g, b].map((n) => n.toString(16).padStart(2, "0")).join("")}`;
}

function hexToColorArray(hex: string, alpha: number): [number, number, number, number] {
  const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return [1, 1, 1, alpha];
  const r = parseInt(m[1].substring(0, 2), 16) / 255;
  const g = parseInt(m[1].substring(2, 4), 16) / 255;
  const b = parseInt(m[1].substring(4, 6), 16) / 255;
  return [srgbToLinear(r), srgbToLinear(g), srgbToLinear(b), alpha];
}

function clamp(value: number, min: number, max: number) {
  return Math.max(min, Math.min(max, value));
}

function AlignIcon(props: { align: TextAlignName }) {
  const lines = () => {
    switch (props.align) {
      case "left":
        return [
          [4, 5, 16],
          [4, 10, 13],
          [4, 15, 15],
        ];
      case "center":
        return [
          [4, 5, 16],
          [6, 10, 14],
          [5, 15, 15],
        ];
      case "right":
        return [
          [4, 5, 16],
          [7, 10, 16],
          [5, 15, 16],
        ];
      case "justify":
        return [
          [4, 5, 16],
          [4, 10, 16],
          [4, 15, 16],
        ];
      default:
        return [];
    }
  };
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 20 20"
      class="h-4 w-4"
      fill="none"
      stroke="currentColor"
      stroke-linecap="round"
      stroke-width="1.8"
    >
      <For each={lines()}>{([x1, y, x2]) => <path d={`M${x1} ${y}H${x2}`} />}</For>
    </svg>
  );
}

/**
 * In-viewport controls for the selected text layer. Rendered into an overlay
 * anchor (see Viewport.tsx) so common text edits stay close to the text.
 *
 * Stops its own pointer/wheel events so clicking the controls never starts a
 * pan, selection change, or zoom on the stage underneath.
 */
export const TextQuickControls: Component<{ layerIdx: () => number }> = (props) => {
  const layers = useLayerStack();
  const { fonts } = useFontList();
  const [expanded, setExpanded] = createSignal(false);

  const text = createMemo(() => {
    const layer = state.layers[props.layerIdx()];
    return layer?.kind === "text" ? (layer.text ?? null) : null;
  });

  const style = createMemo(() => {
    return text()?.style ?? null;
  });

  const setSize = (size: number) => {
    const next = Math.round(clamp(size, MIN_SIZE, MAX_SIZE));
    if (!Number.isFinite(next)) return;
    void layers.updateTextStyle(state.layers[props.layerIdx()].id, { size_px: next });
  };

  const updateStyle = (patch: Partial<TextStyleValues>) => {
    void layers.updateTextStyle(state.layers[props.layerIdx()].id, patch);
  };

  const fluidNumber = (event: Event) => {
    const value = (event.currentTarget as FluidInputElement).value;
    return Number.isFinite(value) ? value : null;
  };

  const stopGesture = (e: Event) => e.stopPropagation();

  const fieldClass =
    "h-6 rounded-4xs border border-white/10 bg-white/8 px-1.5 type-label text-white outline-none focus:border-sky-300/60";
  const fluidInputStyle = {
    height: "24px",
    "--color-input-background": "rgba(255,255,255,0.08)",
    "--color-input-hover-background": "rgba(255,255,255,0.12)",
    "--color-input-active-background": "rgba(255,255,255,0.16)",
    "--color-input-border": "rgba(255,255,255,0.10)",
    "--color-input-active-border": "rgba(125,211,252,0.60)",
    "--value-background-color": "rgba(96,165,250,0.22)",
  };

  return (
    <Show when={style()}>
      {(s) => (
        <div
          role="toolbar"
          aria-label="Text controls"
          class="flex max-w-[min(680px,calc(100vw-32px))] flex-col gap-4xs rounded-lg border border-white/12 bg-[rgba(24,24,28,0.94)] p-4xs type-body text-white shadow-lg backdrop-blur"
          // Isolate from the stage: these would otherwise bubble to the
          // viewport's pan/select/zoom handlers.
          onPointerDown={stopGesture}
          onPointerMove={stopGesture}
          onPointerUp={stopGesture}
          onWheel={stopGesture}
          onDblClick={stopGesture}
        >
          <div class="flex items-center gap-4xs">
            <label class="contents">
              <select
                class={`${fieldClass} w-[100px] max-w-[100px]`}
                title="Font"
                aria-label="Font"
                value={String(s().font_id)}
                onChange={(event) => {
                  const value = Number(event.currentTarget.value);
                  if (Number.isFinite(value)) updateStyle({ font_id: value });
                }}
              >
                <For each={fonts()}>
                  {(font) => (
                    <option class="text-black" value={String(font.font_id)}>
                      {font.family}
                    </option>
                  )}
                </For>
              </select>
            </label>

            <div title="Size">
              <fluid-input
                class="type-label text-white"
                style={{
                  ...fluidInputStyle,
                  width: "88px",
                }}
                value={Math.round(s().size_px)}
                min={MIN_SIZE}
                max={MAX_SIZE}
                steps={1}
                suffix="px"
                title="Size"
                onChange={(event) => {
                  const value = fluidNumber(event);
                  if (value !== null) setSize(value);
                }}
              />
            </div>

            <label class="contents">
              <select
                class={`${fieldClass} w-[70px]`}
                title="Weight"
                aria-label="Weight"
                value={String(s().weight)}
                onChange={(event) => {
                  const value = Number(event.currentTarget.value);
                  if (Number.isFinite(value)) updateStyle({ weight: value });
                }}
              >
                <For each={WEIGHTS}>
                  {(w) => (
                    <option class="text-black" value={String(w)}>
                      {w}
                    </option>
                  )}
                </For>
              </select>
            </label>

            <label class="contents">
              <input
                type="color"
                class="shade-text-color-input h-6 w-6 cursor-pointer overflow-hidden rounded-4xs border border-white/10 bg-transparent p-0"
                title="Color"
                aria-label="Color"
                value={colorArrayToHex(s().color)}
                onInput={(event) => {
                  const next = hexToColorArray(event.currentTarget.value, s().color[3]);
                  updateStyle({ color: next });
                }}
              />
            </label>

            <button
              type="button"
              class={`flex h-6 w-6 items-center justify-center rounded-4xs border font-serif type-input italic ${
                s().italic
                  ? "border-sky-300/60 bg-sky-400/24 text-white"
                  : "border-white/10 bg-white/8 text-white/70 hover:bg-white/12"
              }`}
              title="Italic"
              aria-label="Italic"
              aria-pressed={s().italic}
              onClick={() => updateStyle({ italic: !s().italic })}
            >
              I
            </button>

            <button
              type="button"
              class="mb-0 flex h-6 w-6 items-center justify-center rounded-4xs border border-white/10 bg-white/8 type-input text-white/80 hover:bg-white/12"
              title={
                expanded() ? "Hide advanced text controls" : "Show advanced text controls"
              }
              aria-expanded={expanded()}
              onClick={() => setExpanded((value) => !value)}
            >
              {expanded() ? "−" : "+"}
            </button>
          </div>

          <Show when={expanded()}>
            <div class="flex items-center gap-4xs border-t border-white/10 pt-4xs">
              <div title="Line height">
                <fluid-input
                  class="type-label text-white"
                  style={{
                    ...fluidInputStyle,
                    width: "76px",
                  }}
                  value={s().line_height}
                  min={0.1}
                  max={MAX_LINE_HEIGHT}
                  steps={0.05}
                  title="Line height"
                  aria-label="Line height"
                  onChange={(event) => {
                    const value = fluidNumber(event);
                    if (value !== null) {
                      updateStyle({ line_height: clamp(value, 0.1, MAX_LINE_HEIGHT) });
                    }
                  }}
                />
              </div>

              <div title="Letter spacing">
                <fluid-input
                  class="type-label text-white"
                  style={{
                    ...fluidInputStyle,
                    width: "76px",
                  }}
                  value={s().letter_spacing}
                  min={MIN_LETTER_SPACING}
                  max={MAX_LETTER_SPACING}
                  steps={0.5}
                  suffix="px"
                  title="Letter spacing"
                  aria-label="Letter spacing"
                  onChange={(event) => {
                    const value = fluidNumber(event);
                    if (value !== null) {
                      updateStyle({
                        letter_spacing: clamp(
                          value,
                          MIN_LETTER_SPACING,
                          MAX_LETTER_SPACING,
                        ),
                      });
                    }
                  }}
                />
              </div>

              <label class="contents">
                <div class="flex items-center gap-5xs">
                  <input
                    type="checkbox"
                    class="h-3.5 w-3.5"
                    checked={s().max_width === null}
                    title="Auto width"
                    aria-label="Auto width"
                    onChange={(event) => {
                      updateStyle({
                        max_width: event.currentTarget.checked ? null : 240,
                      });
                    }}
                  />
                  <input
                    type="number"
                    class={`${fieldClass} w-[62px] tabular-nums disabled:opacity-40`}
                    value={s().max_width ?? ""}
                    min="1"
                    step="1"
                    disabled={s().max_width === null}
                    placeholder="Auto"
                    title="Max width"
                    aria-label="Max width"
                    onInput={(event) => {
                      const value = event.currentTarget.valueAsNumber;
                      if (Number.isFinite(value) && value > 0) {
                        updateStyle({ max_width: value });
                      }
                    }}
                  />
                </div>
              </label>

              <div class="flex items-center gap-5xs">
                <For each={ALIGN_OPTIONS}>
                  {(align) => (
                    <button
                      type="button"
                      title={`Align ${align}`}
                      aria-label={`Align ${align}`}
                      class={`flex h-6 w-7 items-center justify-center rounded-4xs border ${
                        s().align === align
                          ? "border-sky-300/60 bg-sky-400/24 text-white"
                          : "border-white/10 bg-white/8 text-white/70 hover:bg-white/12"
                      }`}
                      onClick={() => updateStyle({ align })}
                    >
                      <AlignIcon align={align} />
                    </button>
                  )}
                </For>
              </div>
            </div>
          </Show>
        </div>
      )}
    </Show>
  );
};
