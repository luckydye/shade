import type { ActionDef } from "../utils/actions";
import { mediaPresetStore } from "../utils/media-preset-store";
import { showToast } from "../utils/toast";
import { mediaSelectionStore } from "../utils/use-media-selection";

export const EditorCopy = {
  id: "editor.copy-edits",
  title: "Copy Edits",
  group: "Editor",
  when: (ctx) =>
    (ctx.hasImage && ctx.currentView === "editor") ||
    (ctx.currentView === "media" && ctx.mediaViewFocusedItemId !== null),
  run: async (ctx) => {
    let json: string | null;
    if (ctx.currentView === "media") {
      const item = mediaSelectionStore.focusedBatchItem();
      if (!item) return;
      json = await mediaPresetStore.getSnapshotPresetJson(item.fingerprint, item.path);
      if (!json) {
        showToast("No edits to copy");
        return;
      }
    } else {
      json = await mediaPresetStore.serializeCurrentPreset();
    }
    await navigator.clipboard.writeText(json);
    showToast("Edits copied");
  },
} satisfies ActionDef;
