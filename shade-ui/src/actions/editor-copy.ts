import type { ActionDef } from "../utils/actions";
import { usePresets } from "../utils/use-presets";
import { showToast } from "../utils/toast";
import { useMediaSelection } from "../utils/use-media-selection";

export const EditorCopy = {
  id: "editor.copy-edits",
  title: "Copy Edits",
  group: "Editor",
  when: (ctx) =>
    (ctx.hasImage && ctx.currentView === "editor") ||
    (ctx.currentView === "media" && ctx.mediaViewFocusedItemId !== null),
  run: async (ctx) => {
    const mediaSelection = useMediaSelection();
    const presets = usePresets();
    let json: string | null;
    if (ctx.currentView === "media") {
      const item = mediaSelection.focusedBatchItem();
      if (!item) return;
      json = await presets.getSnapshotPresetJson(item.fingerprint, item.path);
      if (!json) {
        showToast("No edits to copy");
        return;
      }
    } else {
      json = await presets.serializeCurrentPreset();
    }
    await navigator.clipboard.writeText(json);
    showToast("Edits copied");
  },
} satisfies ActionDef;
