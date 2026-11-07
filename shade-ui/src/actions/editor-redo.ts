import type { ActionDef } from "../utils/actions";
import { useLayerStack } from "../utils/use-layer-stack";

export const EditorRedo = {
  id: "editor.redo",
  title: "Redo",
  group: "Editor",
  when: (ctx) => ctx.hasImage,
  run: () => useLayerStack().redo(),
} satisfies ActionDef;
