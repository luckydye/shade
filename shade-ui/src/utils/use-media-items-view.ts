import { type Accessor, createMemo } from "solid-js";
import { mediaItemKey } from "../components/media-view/media-utils";
import { state } from "./editor-store";
import { useLibraryItems } from "./use-library-items";

type CollectionFilter = {
  selectedCollectionId: Accessor<string | null>;
  collectionItemPaths: Accessor<Set<string>>;
};

export function useMediaItemsView(params: {
  selectedLibraryId: Accessor<string | null>;
  collections: CollectionFilter;
}) {
  const {
    items,
    cached: cachedLibraryItems,
    refetch: refetchLibraryItems,
    deleteMediaLibraryItem,
    uploadMediaLibraryFile,
    uploadMediaLibraryPath,
    uploadMediaLibraryUrl,
  } = useLibraryItems(params.selectedLibraryId);
  const refetchItems = () => refetchLibraryItems();

  const activeMediaItemId = createMemo(() =>
    state.activeMediaLibraryId === params.selectedLibraryId()
      ? state.activeMediaItemId
      : null,
  );
  const availableItems = createMemo(() => {
    const current = items();
    if (current?.libraryId === params.selectedLibraryId()) {
      return current.items;
    }
    return cachedLibraryItems() ?? [];
  });
  const displayedItems = createMemo(() => {
    const items = availableItems();
    const fingerprints = params.collections.collectionItemPaths();
    if (
      params.collections.selectedCollectionId() === null ||
      fingerprints.size === 0
    ) {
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
    const selectedLibraryId = params.selectedLibraryId();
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
}
