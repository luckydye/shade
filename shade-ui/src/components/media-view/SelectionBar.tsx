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
  "h-7 rounded-md border border-[var(--border-medium)] bg-[var(--surface)] px-3 text-[10px] font-semibold uppercase tracking-[0.03em] text-[var(--text-muted)] transition-colors hover:border-[var(--border-active)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[var(--border-active)] disabled:opacity-40";

const dangerButtonClass =
  "h-7 rounded-md border border-[var(--danger-border)] bg-transparent px-3 text-[10px] font-semibold uppercase tracking-[0.03em] text-[var(--danger-text)] transition-colors hover:border-[var(--danger-hover-border)] hover:text-[var(--danger-hover-text)] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[var(--danger-hover-border)] disabled:opacity-40";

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
      <div class="pointer-events-none absolute inset-x-0 bottom-2 z-30 flex px-2">
        <div class="pointer-events-auto flex w-full items-center justify-between gap-2 rounded-xl border border-[var(--border-medium)] bg-[var(--panel-bg)] px-3 py-1.5 shadow-[0_12px_32px_rgba(0,0,0,0.22)]">
          <p class="whitespace-nowrap pl-1 text-[11px] font-medium text-[var(--text-dim)]">
            {selectedCount()} selected
          </p>
          <div class="flex items-center gap-2">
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
                <div class="absolute top-full right-0 mt-1 min-w-[180px] rounded-lg border border-[var(--border-medium)] bg-[var(--panel-bg)] py-1 shadow-[0_8px_24px_rgba(0,0,0,0.2)]">
                  <Show
                    when={presets().length > 0}
                    fallback={
                      <div class="px-3 py-2 text-[11px] font-medium text-[var(--text-faint)]">
                        No presets saved
                      </div>
                    }
                  >
                    <For each={presets()}>
                      {(preset) => (
                        <button
                          type="button"
                          class="flex h-7 w-full items-center px-3 text-left text-[11px] font-semibold uppercase tracking-[0.03em] text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)] disabled:opacity-40"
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
                      class="flex h-7 w-full items-center border-t border-[var(--border)] px-3 text-left text-[11px] font-semibold uppercase tracking-[0.03em] text-[var(--danger-text)] hover:bg-[var(--surface-hover)] disabled:opacity-40"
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
                <div class="absolute top-full right-0 mt-1 min-w-[160px] rounded-lg border border-[var(--border-medium)] bg-[var(--panel-bg)] py-1 shadow-[0_8px_24px_rgba(0,0,0,0.2)]">
                  <For each={collections.collections()}>
                    {(col) => (
                      <button
                        type="button"
                        class="flex h-7 w-full items-center px-3 text-left text-[11px] font-semibold uppercase tracking-[0.03em] text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)]"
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
                    class="flex h-7 w-full items-center border-t border-[var(--border)] px-3 text-left text-[11px] font-semibold uppercase tracking-[0.03em] text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)]"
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
