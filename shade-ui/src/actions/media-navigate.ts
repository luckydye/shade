import type { ActionDef } from "../utils/actions";
import { useMediaViewStore } from "../utils/media-view-store";
import { mediaSelectionStore } from "../utils/use-media-selection";
import { mediaLibrarySelected } from "./media-helpers";

function mediaNavigateAction(
  id: string,
  title: string,
  direction: "left" | "right" | "up" | "down",
): ActionDef {
  return {
    id,
    title,
    group: "Media",
    when: mediaLibrarySelected,
    run: () => {
      useMediaViewStore().setKeyboardNavActive(true);
      mediaSelectionStore.navigateFocus(direction);
    },
  };
}

export const MediaNavigateUp = mediaNavigateAction(
  "media.navigate-up",
  "Navigate Up",
  "up",
);
export const MediaNavigateDown = mediaNavigateAction(
  "media.navigate-down",
  "Navigate Down",
  "down",
);
export const MediaNavigateLeft = mediaNavigateAction(
  "media.navigate-left",
  "Navigate Left",
  "left",
);
export const MediaNavigateRight = mediaNavigateAction(
  "media.navigate-right",
  "Navigate Right",
  "right",
);
