import { type Component, createMemo, For, Show } from "solid-js";
import { state } from "../utils/editor-store";
import { useLayerStack } from "../utils/use-layer-stack";

const WEIGHTS = [100, 200, 300, 400, 500, 600, 700, 800, 900];
const SIZE_STEP = 4;
const MIN_SIZE = 0;
const MAX_SIZE = 2000;

/**
 * Compact in-viewport controls for the selected text layer — size and weight.
 * Rendered into an overlay anchor (see Viewport.tsx) so it floats above the
 * text's bounding box. It mirrors the size/weight fields in the sidebar
 * TextLayerEditor but keeps them in reach without leaving the canvas.
 *
 * Stops its own pointer/wheel events so clicking the controls never starts a
 * pan, selection change, or zoom on the stage underneath.
 */
export const TextQuickControls: Component<{ layerIdx: () => number }> = (props) => {
  const layers = useLayerStack();

  const style = createMemo(() => {
    const layer = state.layers[props.layerIdx()];
    return layer?.kind === "text" ? (layer.text?.style ?? null) : null;
  });

  const setSize = (size: number) => {
    const next = Math.round(Math.max(MIN_SIZE, Math.min(MAX_SIZE, size)));
    if (!Number.isFinite(next)) return;
    void layers.updateTextStyle(props.layerIdx(), { size_px: next });
  };

  const stopGesture = (e: Event) => e.stopPropagation();

  const BTN =
    "flex h-6 w-6 items-center justify-center rounded text-white/85 hover:bg-white/12 active:bg-white/20";

  return (
    <Show when={style()}>
      {(s) => (
        <div
          role="toolbar"
          aria-label="Text size and weight"
          class="flex items-center gap-1 rounded-lg border border-white/12 bg-[rgba(24,24,28,0.92)] px-1.5 py-1 text-[12px] text-white shadow-lg backdrop-blur"
          // Isolate from the stage: these would otherwise bubble to the
          // viewport's pan/select/zoom handlers.
          onPointerDown={stopGesture}
          onPointerMove={stopGesture}
          onPointerUp={stopGesture}
          onWheel={stopGesture}
          onDblClick={stopGesture}
        >
          <button
            type="button"
            class={BTN}
            title="Smaller"
            onClick={() => setSize(s().size_px - SIZE_STEP)}
          >
            A−
          </button>
          <input
            type="number"
            class="w-12 rounded bg-white/8 px-1 py-0.5 text-center tabular-nums text-white focus:outline-none focus:ring-1 focus:ring-[var(--accent,#60a5fa)]"
            value={Math.round(s().size_px)}
            onInput={(e) => {
              const value = Number((e.currentTarget as HTMLInputElement).value);
              if (Number.isFinite(value)) setSize(value);
            }}
          />
          <button
            type="button"
            class={`${BTN} text-[15px]`}
            title="Larger"
            onClick={() => setSize(s().size_px + SIZE_STEP)}
          >
            A+
          </button>

          <span class="mx-0.5 h-4 w-px bg-white/15" />

          <select
            class="rounded bg-white/8 px-1 py-0.5 text-white focus:outline-none focus:ring-1 focus:ring-[var(--accent,#60a5fa)]"
            title="Weight"
            value={String(s().weight)}
            onChange={(e) => {
              const value = Number((e.currentTarget as HTMLSelectElement).value);
              if (Number.isFinite(value)) {
                void layers.updateTextStyle(props.layerIdx(), { weight: value });
              }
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
        </div>
      )}
    </Show>
  );
};
