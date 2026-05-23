import type { ActionDef } from "../utils/actions";
import { mediaSelectionState } from "../utils/media-selection-state";
import { mediaSelectionStore } from "../utils/use-media-selection";

export const MediaToggleSelection = {
  id: "media.toggle-selection",
  title: "Toggle Image Selection",
  group: "Media",
  when: (ctx) => ctx.currentView === "media" && ctx.mediaViewFocusedItemId !== null,
  run: () => {
    const id = mediaSelectionState.focusedItemId();
    if (!id) return;
    mediaSelectionStore.toggleMediaSelection(id);
  },
} satisfies ActionDef;
