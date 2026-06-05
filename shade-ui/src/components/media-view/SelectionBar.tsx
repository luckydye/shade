import type { Component } from "solid-js";
import { For, Show } from "solid-js";
import { cancelMediaSelection } from "../../actions/media-cancel-selection";
import { useCollections } from "../../utils/use-collections";
import { useMediaItemActions } from "../../utils/use-media-item-actions";
import { useMediaItems } from "../../utils/use-media-items";
import { useMediaLibrary } from "../../utils/use-media-library";
import { useMediaSelection } from "../../utils/use-media-selection";
import { useMediaUi } from "../../utils/use-media-ui";
import { usePresets } from "../../utils/use-presets";
import { Button } from "../Button";

const buttonClass =
  "h-7 rounded-md border border-(--style-base-border) bg-(--style-base-surface) px-3xs type-control-xs text-(--style-base-text-muted) transition-colors hover:border-(--style-base-border-active) hover:bg-(--style-base-surface-hover) hover:text-(--style-base-text) focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-base-border-active) disabled:opacity-40";

const dangerButtonClass =
  "h-7 rounded-md border border-(--style-danger-border) bg-transparent px-3xs type-control-xs text-(--style-danger-text) transition-colors hover:border-(--style-danger-hover-border) hover:text-(--style-danger-hover-text) focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-danger-hover-border) disabled:opacity-40";

export const SelectionBar: Component = () => {
  const collections = useCollections();
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const mediaSelection = useMediaSelection();
  const mediaUi = useMediaUi();
  const presetStore = usePresets();
  const itemActions = useMediaItemActions();
  const selectedCount = () => mediaSelection.selectedMediaItemIds().length;
  const presets = () => presetStore.presets() ?? [];
  const selectedCollectionFileHashes = () =>
    mediaSelection.selectedMediaItemIds().map((itemId) => {
      const item = mediaItems.itemsById().get(itemId);
      if (!item) {
        throw new Error(`selected media item not found: ${itemId}`);
      }
      if (item.kind !== "local") {
        throw new Error(`collection item is not local: ${itemId}`);
      }
      return item.fingerprint ?? item.path;
    });
  return (
    <Show when={selectedCount() > 0}>
      <div class="pointer-events-none absolute inset-x-0 bottom-2 z-30 flex px-4xs">
        <div class="pointer-events-auto flex w-full items-center justify-between gap-4xs rounded-xl border border-(--style-base-border) bg-(--style-panel) px-3xs py-1.5 shadow-floating-lg">
          <p class="whitespace-nowrap pl-5xs type-label text-(--style-base-text-faint)">
            {selectedCount()} selected
          </p>
          <div class="flex items-center gap-4xs">
            <Button
              type="button"
              class={buttonClass}
              onClick={() => void itemActions.handleOpenSelectedItems()}
            >
              Open Selected
            </Button>
            <Button
              type="button"
              class={buttonClass}
              disabled={mediaUi.isSubmitting()}
              onClick={() => void itemActions.handleExportSelected()}
            >
              Export Selected
            </Button>
            <div class="relative">
              <Button
                type="button"
                class={buttonClass}
                disabled={mediaUi.isSubmitting() || selectedCount() === 0}
                onClick={() => {
                  mediaUi.setShowApplyPresetMenu(!mediaUi.showApplyPresetMenu());
                  if (!presetStore.presets()) {
                    void presetStore.refetch();
                  }
                }}
              >
                Apply Preset
              </Button>
              <Show when={mediaUi.showApplyPresetMenu()}>
                <div class="absolute top-full right-0 mt-5xs min-w-[180px] rounded-lg border border-(--style-base-border) bg-(--style-panel) py-5xs shadow-floating">
                  <Show
                    when={presets().length > 0}
                    fallback={
                      <div class="px-3xs py-4xs type-label text-(--style-base-text-faint)">
                        No presets saved
                      </div>
                    }
                  >
                    <For each={presets()}>
                      {(preset) => (
                        <button
                          type="button"
                          class="flex h-7 w-full items-center px-3xs text-left type-control text-(--style-base-text-muted) hover:bg-(--style-base-surface-hover) hover:text-(--style-base-text) disabled:opacity-40"
                          disabled={mediaUi.isSubmitting()}
                          onClick={() =>
                            void itemActions.handleApplyPresetToSelected(preset.name)
                          }
                        >
                          {preset.name}
                        </button>
                      )}
                    </For>
                    <button
                      type="button"
                      class="flex h-7 w-full items-center border-t border-(--style-base-border) px-3xs text-left type-control text-(--style-danger-text) hover:bg-(--style-base-surface-hover) disabled:opacity-40"
                      disabled={mediaUi.isSubmitting()}
                      onClick={() => void itemActions.handleClearEditsForSelected()}
                    >
                      Clear Edits
                    </button>
                  </Show>
                </div>
              </Show>
            </div>
            <div class="relative">
              <Button
                type="button"
                class={buttonClass}
                onClick={() =>
                  mediaUi.setShowAddToCollectionMenu(!mediaUi.showAddToCollectionMenu())
                }
              >
                Add to Collection
              </Button>
              <Show when={mediaUi.showAddToCollectionMenu()}>
                <div class="absolute top-full right-0 mt-5xs min-w-[160px] rounded-lg border border-(--style-base-border) bg-(--style-panel) py-5xs shadow-floating">
                  <For each={collections.collections()}>
                    {(col) => (
                      <button
                        type="button"
                        class="flex h-7 w-full items-center px-3xs text-left type-control text-(--style-base-text-muted) hover:bg-(--style-base-surface-hover) hover:text-(--style-base-text)"
                        onClick={() =>
                          void collections.handleAddToCollection(
                            col.id,
                            selectedCollectionFileHashes(),
                          )
                        }
                      >
                        {col.name}
                      </button>
                    )}
                  </For>
                  <button
                    type="button"
                    class="flex h-7 w-full items-center border-t border-(--style-base-border) px-3xs text-left type-control text-(--style-base-text-muted) hover:bg-(--style-base-surface-hover) hover:text-(--style-base-text)"
                    onClick={() =>
                      void collections.handleCreateAndAddToCollection(
                        selectedCollectionFileHashes(),
                      )
                    }
                  >
                    + New Collection
                  </button>
                </div>
              </Show>
            </div>
            <Show when={collections.selectedCollectionId()}>
              <Button
                type="button"
                class={dangerButtonClass}
                onClick={() =>
                  void collections
                    .handleRemoveFromCollection(selectedCollectionFileHashes())
                    .then(() => mediaSelection.setSelectedMediaItemIds([]))
                }
              >
                Remove from Collection
              </Button>
            </Show>
            <Show when={mediaLibrary.canWriteSelectedLibrary()}>
              <Button
                type="button"
                class={dangerButtonClass}
                disabled={mediaUi.isSubmitting()}
                onClick={() => void itemActions.handleDeleteSelectedItems()}
              >
                Delete Selected
              </Button>
            </Show>
            <Button type="button" class={buttonClass} onClick={cancelMediaSelection}>
              Clear
            </Button>
          </div>
        </div>
      </div>
    </Show>
  );
};
