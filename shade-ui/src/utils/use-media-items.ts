import { createMemo, createRoot } from "solid-js";
import { state } from "./editor-store";
import { mediaItemKey } from "./media-utils";
import { useCollections } from "./use-collections";
import { useLibraryItems } from "./use-library-items";
import { useMediaLibrary } from "./use-media-library";

const mediaItemsStore = createRoot(() => {
  const mediaLibrary = useMediaLibrary();
  const collections = useCollections();
  const {
    items,
    cached: cachedLibraryItems,
    refetch: refetchLibraryItems,
    deleteMediaLibraryItem,
    uploadMediaLibraryFile,
    uploadMediaLibraryPath,
    uploadMediaLibraryUrl,
  } = useLibraryItems(mediaLibrary.selectedLibraryId);
  const refetchItems = () => refetchLibraryItems();

  const activeMediaItemId = createMemo(() =>
    state.activeMediaLibraryId === mediaLibrary.selectedLibraryId()
      ? state.activeMediaItemId
      : null,
  );
  const availableItems = createMemo(() => {
    const current = items();
    if (current?.libraryId === mediaLibrary.selectedLibraryId()) {
      return current.items;
    }
    return cachedLibraryItems() ?? [];
  });
  const displayedItems = createMemo(() => {
    const items = availableItems();
    const fingerprints = collections.collectionItemPaths();
    if (collections.selectedCollectionId() === null || fingerprints.size === 0) {
      return items;
    }
    return items.filter(
      (item) => item.kind === "local" && fingerprints.has(item.fingerprint ?? item.path),
    );
  });
  const flatItemIds = createMemo(() =>
    displayedItems().map((item) => mediaItemKey(item)),
  );
  const itemsById = createMemo(
    () => new Map(displayedItems().map((item) => [mediaItemKey(item), item])),
  );
  const isLibraryScanComplete = createMemo(() => {
    const selectedLibraryId = mediaLibrary.selectedLibraryId();
    const current = items();
    if (!selectedLibraryId || selectedLibraryId.startsWith("peer:")) {
      return true;
    }
    if (!current || current.libraryId !== selectedLibraryId) {
      return false;
    }
    return current.isComplete;
  });

  return {
    items,
    activeMediaItemId,
    availableItemCount: () => availableItems().length,
    displayedItems,
    flatItemIds,
    isLibraryScanComplete,
    itemsLoading: () => items.loading,
    itemsById,
    refetchItems,
    deleteMediaLibraryItem,
    uploadMediaLibraryFile,
    uploadMediaLibraryPath,
    uploadMediaLibraryUrl,
  };
});

export function useMediaItems() {
  return mediaItemsStore;
}
