import { createEffect, createMemo, createRoot, createSignal } from "solid-js";
import { useMediaItems } from "./use-media-items";
import { useMediaUi } from "./use-media-ui";

const mediaSelectionStore = createRoot(() => {
  const mediaItems = useMediaItems();
  const mediaUi = useMediaUi();
  const [selectedMediaItemIds, setSelectedMediaItemIds] = createSignal<string[]>([]);
  const selectedMediaItemIdSet = createMemo(() => new Set(selectedMediaItemIds()));
  const [focusedItemId, setFocusedItemId] = createSignal<string | null>(null);
  const [lastSelectedMediaItemId, setLastSelectedMediaItemId] = createSignal<
    string | null
  >(null);

  const focusedItem = createMemo(() => {
    const id = focusedItemId();
    return (id ? mediaItems.itemsById().get(id) : undefined) ?? null;
  });

  const toggleMediaSelection = (itemId: string) => {
    setLastSelectedMediaItemId(itemId);
    mediaUi.setMediaActionStatus(null);
    setSelectedMediaItemIds((current) =>
      current.includes(itemId)
        ? current.filter((candidate) => candidate !== itemId)
        : [...current, itemId],
    );
  };

  const rangeSelectMedia = (itemId: string, itemIds = mediaItems.flatItemIds()) => {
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
    setSelectedMediaItemIds((current) => {
      const result = new Set(current);
      for (const id of rangeIds) result.add(id);
      return [...result];
    });
    mediaUi.setMediaActionStatus(null);
    setLastSelectedMediaItemId(itemId);
  };

  const clearMediaSelection = () => {
    setSelectedMediaItemIds([]);
    setLastSelectedMediaItemId(null);
    mediaUi.setMediaActionStatus(null);
  };

  createEffect(() => {
    const availableItemIds = new Set(mediaItems.flatItemIds());
    setSelectedMediaItemIds((current) => {
      const next = current.filter((id) => availableItemIds.has(id));
      return next.length === current.length ? current : next;
    });
  });

  createEffect(() => {
    const id = focusedItemId();
    if (!id) return;
    const ids = new Set(mediaItems.flatItemIds());
    if (!ids.has(id)) {
      setFocusedItemId(null);
    }
  });

  return {
    selectedMediaItemIds,
    setSelectedMediaItemIds,
    selectedMediaItemIdSet,
    focusedItemId,
    setFocusedItemId,
    focusedItem,
    toggleMediaSelection,
    rangeSelectMedia,
    clearMediaSelection,
  };
});

export function useMediaSelection() {
  return mediaSelectionStore;
}
