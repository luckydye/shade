import { createEffect, createMemo, createRoot, createSignal } from "solid-js";
import { mediaItemKey } from "./media-utils";
import { mediaItemsStore } from "./media-items-store";
import { mediaSelectionState } from "./media-selection-state";
import { mediaUiStore } from "./media-ui-store";
import type { MediaItem } from "./use-library-items";

type MediaBatchItem = {
  path: string;
  fingerprint: string | null;
  kind: "local" | "peer";
  peerId?: string;
  id?: string;
};

function mediaItemToBatchItem(item: MediaItem): MediaBatchItem {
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

export const mediaSelectionStore = createRoot(() => {
  const [lastSelectedMediaItemId, setLastSelectedMediaItemId] = createSignal<
    string | null
  >(null);

  const focusedBatchItem = createMemo(() => {
    const id = mediaSelectionState.focusedItemId();
    const item = id ? mediaItemsStore.itemsById().get(id) : undefined;
    return item ? mediaItemToBatchItem(item) : null;
  });

  const toggleMediaSelection = (itemId: string) => {
    setLastSelectedMediaItemId(itemId);
    mediaUiStore.setMediaActionStatus(null);
    mediaSelectionState.setSelectedMediaItemIds((current) =>
      current.includes(itemId)
        ? current.filter((candidate) => candidate !== itemId)
        : [...current, itemId],
    );
  };

  const rangeSelectMedia = (itemId: string, itemIds = mediaItemsStore.flatItemIds()) => {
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
    mediaSelectionState.setSelectedMediaItemIds((current) => {
      const result = new Set(current);
      for (const id of rangeIds) result.add(id);
      return [...result];
    });
    mediaUiStore.setMediaActionStatus(null);
    setLastSelectedMediaItemId(itemId);
  };

  createEffect(() => {
    const availableItemIds = new Set(mediaItemsStore.flatItemIds());
    mediaSelectionState.setSelectedMediaItemIds((current) => {
      const next = current.filter((id) => availableItemIds.has(id));
      return next.length === current.length ? current : next;
    });
  });

  createEffect(() => {
    const id = mediaSelectionState.focusedItemId();
    if (!id) return;
    const ids = new Set(mediaItemsStore.flatItemIds());
    if (!ids.has(id)) {
      mediaSelectionState.setFocusedItemId(null);
    }
  });

  return {
    focusedBatchItem,
    toggleMediaSelection,
    rangeSelectMedia,
  };
});
