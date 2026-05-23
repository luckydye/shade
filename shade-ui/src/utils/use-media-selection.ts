import { createEffect, createMemo, createRoot, createSignal } from "solid-js";
import { mediaItemKey } from "../components/media-view/media-utils";
import { useMediaViewStore } from "./media-view-store";
import {
  setMediaViewFocusedItem,
  setMediaViewFocusedItemId,
  setMediaViewSelectedBatchItems,
  setMediaViewSelectedItemIds,
  setMediaViewSelectedLibraryId,
} from "./media-view-context";
import type { MediaItem } from "./use-library-items";

export type MediaSelectionStore = ReturnType<typeof useMediaSelection>;

export const mediaSelectionStore = createRoot(() => useMediaSelection());

export function useMediaSelectionStore() {
  return mediaSelectionStore;
}

function mediaItemToBatchItem(item: MediaItem) {
  return item.kind === "peer"
    ? {
        path: item.name,
        fingerprint: item.fingerprint,
        kind: "peer" as const,
        peerId: item.peerId,
        id: item.id,
      }
    : { path: item.path, fingerprint: item.fingerprint, kind: "local" as const };
}

export function useMediaSelection() {
  const store = useMediaViewStore();
  const [lastSelectedMediaItemId, setLastSelectedMediaItemId] = createSignal<
    string | null
  >(null);

  const selectedMediaItemIdSet = createMemo(() => new Set(store.selectedMediaItemIds()));

  const clearSelection = () => {
    store.setSelectedMediaItemIds([]);
    store.setMediaActionStatus(null);
  };

  const toggleMediaSelection = (itemId: string) => {
    setLastSelectedMediaItemId(itemId);
    store.setMediaActionStatus(null);
    store.setSelectedMediaItemIds((current) =>
      current.includes(itemId)
        ? current.filter((candidate) => candidate !== itemId)
        : [...current, itemId],
    );
  };

  const rangeSelectMedia = (itemId: string, itemIds = store.flatItemIds()) => {
    const lastId = lastSelectedMediaItemId();
    const fromIndex = lastId != null ? itemIds.indexOf(lastId) : -1;
    const toIndex = itemIds.indexOf(itemId);
    if (fromIndex === -1 || toIndex === -1) {
      toggleMediaSelection(itemId);
      return;
    }
    const [start, end] =
      fromIndex <= toIndex ? [fromIndex, toIndex] : [toIndex, fromIndex];
    const rangeIds = itemIds.slice(start, end + 1);
    store.setSelectedMediaItemIds((current) => {
      const result = new Set(current);
      for (const id of rangeIds) result.add(id);
      return [...result];
    });
    store.setMediaActionStatus(null);
    setLastSelectedMediaItemId(itemId);
  };

  createEffect(() => {
    setMediaViewFocusedItemId(store.focusedItemId());
    const id = store.focusedItemId();
    const item = id ? store.itemsById().get(id) : undefined;
    setMediaViewFocusedItem(item ? mediaItemToBatchItem(item) : null);
  });

  createEffect(() => {
    setMediaViewSelectedItemIds(store.selectedMediaItemIds());
  });

  createEffect(() => {
    setMediaViewSelectedLibraryId(store.selectedLibraryId());
  });

  createEffect(() => {
    const byId = store.itemsById();
    const batchItems = store
      .selectedMediaItemIds()
      .map((id) => byId.get(id))
      .filter((item): item is MediaItem => !!item)
      .map(mediaItemToBatchItem);
    setMediaViewSelectedBatchItems(batchItems);
  });

  createEffect(() => {
    const availableItemIds = new Set(store.flatItemIds());
    store.setSelectedMediaItemIds((current) => {
      const next = current.filter((id) => availableItemIds.has(id));
      return next.length === current.length ? current : next;
    });
  });

  createEffect(() => {
    const id = store.focusedItemId();
    if (!id) return;
    const ids = new Set(store.flatItemIds());
    if (!ids.has(id)) {
      store.setFocusedItemId(null);
    }
  });

  return {
    selectedMediaItemIds: store.selectedMediaItemIds,
    setSelectedMediaItemIds: store.setSelectedMediaItemIds,
    selectedMediaItemIdSet,
    focusedItemId: store.focusedItemId,
    setFocusedItemId: store.setFocusedItemId,
    clearSelection,
    toggleMediaSelection,
    rangeSelectMedia,
  };
}
