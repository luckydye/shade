import type { ActionDef } from "../utils/actions";
import { mediaItemsStore } from "../utils/media-items-store";
import { mediaSelectionState } from "../utils/media-selection-state";
import { mediaItemKey } from "../utils/media-utils";

export const MediaSelectAll = {
  id: "media.select-all",
  title: "Select All Images",
  group: "Media",
  run: () => {
    const ids = mediaItemsStore.displayedItems().map(mediaItemKey);
    mediaSelectionState.setSelectedMediaItemIds(ids);
    if (!mediaSelectionState.focusedItemId() && ids.length > 0) {
      mediaSelectionState.setFocusedItemId(ids[0]);
    }
  },
} satisfies ActionDef;
