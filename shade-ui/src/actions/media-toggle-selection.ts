import type { ActionDef } from "../utils/actions";
import { useMediaViewStore } from "../utils/media-view-store";
import { mediaSelectionStore } from "../utils/use-media-selection";

export const MediaToggleSelection = {
  id: "media.toggle-selection",
  title: "Toggle Image Selection",
  group: "Media",
  when: (ctx) => ctx.currentView === "media" && ctx.mediaViewFocusedItemId !== null,
  run: () => {
    const store = useMediaViewStore();
    const id = store.focusedItemId();
    if (!id) return;
    store.setKeyboardNavActive(true);
    mediaSelectionStore.toggleMediaSelection(id);
  },
} satisfies ActionDef;
