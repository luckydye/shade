import { openMediaItem } from "./media-utils";
import { useLayerStack } from "./use-layer-stack";
import type { MediaItem } from "./use-library-items";
import { useMediaItems } from "./use-media-items";
import { useMediaLibrary } from "./use-media-library";
import { useMediaSelection } from "./use-media-selection";
import { useMediaUi } from "./use-media-ui";
import { useOpenImage } from "./use-open-image";

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function useMediaItemActions() {
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const mediaSelection = useMediaSelection();
  const mediaUi = useMediaUi();
  const layerOps = useLayerStack();
  const selectedItems = () =>
    mediaSelection
      .selectedMediaItemIds()
      .map((id) => mediaItems.itemsById().get(id))
      .filter(Boolean) as MediaItem[];

  async function handleOpenItem(item: MediaItem, libraryId: string, src: string | null) {
    mediaSelection.setSelectedMediaItemIds([]);
    mediaUi.setError(null);
    try {
      await openMediaItem(item, libraryId, src);
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
    }
  }

  async function handleOpenSelectedItems() {
    const libraryId = mediaLibrary.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot open selected media without a library");
    }
    const itemIds = mediaSelection.selectedMediaItemIds();
    if (itemIds.length === 0) {
      return;
    }
    mediaUi.setError(null);
    try {
      for (const [index, itemId] of itemIds.entries()) {
        const item = mediaItems.itemsById().get(itemId);
        if (!item) {
          throw new Error(`selected media item not found: ${itemId}`);
        }
        await openMediaItem(item, libraryId, null, index === 0 ? "replace" : "append");
      }
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
    }
  }

  async function handleApplyPresetToSelected(name: string) {
    const libraryId = mediaLibrary.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot apply a preset without a selected library");
    }
    const itemIds = mediaSelection.selectedMediaItemIds();
    if (itemIds.length === 0) {
      throw new Error("select at least one image to apply a preset");
    }
    mediaUi.setShowApplyPresetMenu(false);
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    mediaUi.setMediaActionStatus(
      `Applying ${name} to ${itemIds.length} image${itemIds.length > 1 ? "s" : ""}...`,
    );
    try {
      const items = selectedItems();
      for (const [index, item] of items.entries()) {
        await useOpenImage().open(item.path);
        await layerOps.applyPresetSnapshot(name);
        mediaUi.setMediaActionStatus(`Applying ${name}... (${index + 1}/${items.length})`);
      }
      mediaUi.setMediaActionStatus(
        `Applied ${name} and saved ${items.length} snapshot${items.length > 1 ? "s" : ""}`,
      );
      await mediaItems.refetchItems();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
      mediaUi.setMediaActionStatus(null);
    } finally {
      mediaUi.setIsSubmitting(false);
    }
  }

  return {
    handleOpenItem,
    handleOpenSelectedItems,
    handleApplyPresetToSelected,
  };
}
