import type { ActionDef } from "../utils/actions";
import { useMediaItems } from "../utils/use-media-items";
import { mediaItemKey } from "../utils/media-utils";
import { useMediaSelection } from "../utils/use-media-selection";

export const MediaSelectAll = {
  id: "media.select-all",
  title: "Select All Images",
  group: "Media",
  run: () => {
    const mediaItems = useMediaItems();
    const mediaSelection = useMediaSelection();
    const ids = mediaItems.displayedItems().map(mediaItemKey);
    mediaSelection.setSelectedMediaItemIds(ids);
    if (!mediaSelection.focusedItemId() && ids.length > 0) {
      mediaSelection.setFocusedItemId(ids[0]);
    }
  },
} satisfies ActionDef;
