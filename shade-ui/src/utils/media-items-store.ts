import { createRoot } from "solid-js";
import { mediaCollectionsStore } from "./media-collections-store";
import { mediaLibraryStore } from "./media-library-store";
import { useMediaItemsView } from "./use-media-items-view";

export const mediaItemsStore = createRoot(() =>
  useMediaItemsView({
    selectedLibraryId: mediaLibraryStore.selectedLibraryId,
    collections: mediaCollectionsStore,
  }),
);
