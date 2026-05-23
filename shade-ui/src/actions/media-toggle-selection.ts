import type { ActionDef } from "../utils/actions";
import { useMediaSelection } from "../utils/use-media-selection";

export const MediaToggleSelection = {
  id: "media.toggle-selection",
  title: "Toggle Image Selection",
  group: "Media",
  when: (ctx) => ctx.currentView === "media" && ctx.mediaViewFocusedItemId !== null,
  run: () => {
    const mediaSelection = useMediaSelection();
    const id = mediaSelection.focusedItemId();
    if (!id) return;
    mediaSelection.toggleMediaSelection(id);
  },
} satisfies ActionDef;
