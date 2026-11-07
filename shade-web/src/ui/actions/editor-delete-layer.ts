import type { ActionDef } from "../utils/actions";
import { state } from "../utils/editor-store";
import { useLayerStack } from "../utils/use-layer-stack";

export const EditorDeleteLayer = {
  id: "editor.delete-layer",
  title: "Delete Layer",
  group: "Editor",
  when: (ctx) =>
    ctx.currentView === "editor" &&
    ctx.selectedLayerPart === "layer" &&
    state.layers[ctx.selectedLayerIdx]?.kind === "text",
  run: async (ctx) => {
    const idx = ctx.selectedLayerIdx;
    if (state.layers[idx]?.kind !== "text") return;
    await useLayerStack().deleteLayer(idx);
  },
} satisfies ActionDef;
