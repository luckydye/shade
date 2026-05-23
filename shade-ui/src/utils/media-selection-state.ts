import { createMemo, createRoot, createSignal, type Setter } from "solid-js";

export type MediaSelectionState = {
  selectedMediaItemIds: () => string[];
  setSelectedMediaItemIds: Setter<string[]>;
  selectedMediaItemIdSet: () => Set<string>;
  focusedItemId: () => string | null;
  setFocusedItemId: Setter<string | null>;
};

export const mediaSelectionState = createRoot(() => {
  const [selectedMediaItemIds, setSelectedMediaItemIds] = createSignal<string[]>([]);
  const selectedMediaItemIdSet = createMemo(() => new Set(selectedMediaItemIds()));
  const [focusedItemId, setFocusedItemId] = createSignal<string | null>(null);

  return {
    selectedMediaItemIds,
    setSelectedMediaItemIds,
    selectedMediaItemIdSet,
    focusedItemId,
    setFocusedItemId,
  } satisfies MediaSelectionState;
});
