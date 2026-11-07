import type { ActionDef } from "../utils/actions";
import { useLayerStack } from "../utils/use-layer-stack";

export const EditorUndo = {
  id: "editor.undo",
  title: "Undo",
  group: "Editor",
  when: (ctx) => ctx.hasImage,
  run: () => useLayerStack().undo(),
} satisfies ActionDef;
