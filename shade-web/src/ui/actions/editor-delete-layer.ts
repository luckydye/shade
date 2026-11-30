import type { LayerId } from "../types";
import type { ActionDef } from "../utils/actions";
import { state } from "../utils/editor-store";
import { useLayerStack } from "../utils/use-layer-stack";

const selectedTextLayer = (id: LayerId | null) =>
  state.layers.find((layer) => layer.id === id && layer.kind === "text");

export const EditorDeleteLayer = {
  id: "editor.delete-layer",
  title: "Delete Layer",
  group: "Editor",
  when: (ctx) =>
    ctx.currentView === "editor" &&
    ctx.selectedLayerPart === "layer" &&
    selectedTextLayer(ctx.selectedLayerId) !== undefined,
  run: async (ctx) => {
    const layer = selectedTextLayer(ctx.selectedLayerId);
    if (!layer) return;
    await useLayerStack().deleteLayer(layer.id);
  },
} satisfies ActionDef;
