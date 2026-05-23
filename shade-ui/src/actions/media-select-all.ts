import type { ActionDef } from "../utils/actions";
import { useMediaViewStore } from "../utils/media-view-store";
import { mediaLibrarySelected } from "./media-helpers";

export const MediaSelectAll = {
  id: "media.select-all",
  title: "Select All Images",
  group: "Media",
  when: mediaLibrarySelected,
  run: () => {
    const store = useMediaViewStore();
    store.setKeyboardNavActive(true);
    const ids = store.flatItemIds();
    store.setSelectedMediaItemIds(ids);
    if (!store.focusedItemId() && ids.length > 0) {
      store.setFocusedItemId(ids[0]);
    }
  },
} satisfies ActionDef;
