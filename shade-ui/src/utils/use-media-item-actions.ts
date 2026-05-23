import { createRoot } from "solid-js";
import { openMediaItem } from "./media-utils";
import { isTauriRuntime } from "../utils";
import type { MediaItem } from "./use-library-items";
import { useBatchOperations } from "./use-batch-operations";
import { useLayerStack } from "./use-layer-stack";
import { useMediaLibraryList } from "./use-media-library-list";
import { useOpenImage } from "./use-open-image";
import { mediaItemsStore } from "./media-items-store";
import { mediaLibraryStore } from "./media-library-store";
import { mediaSelectionState } from "./media-selection-state";
import { mediaUiStore } from "./media-ui-store";

const mediaBatchStore = createRoot(() => useBatchOperations());

type LocalMediaItem = Extract<MediaItem, { kind: "local" }>;

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function useMediaItemActions() {
  const layerOps = useLayerStack();
  const { pickDirectory } = useMediaLibraryList();
  const selectedItems = () =>
    mediaSelectionState
      .selectedMediaItemIds()
      .map((id) => mediaItemsStore.itemsById().get(id))
      .filter(Boolean) as MediaItem[];

  async function handleOpenItem(item: MediaItem, libraryId: string, src: string | null) {
    mediaSelectionState.setSelectedMediaItemIds([]);
    mediaUiStore.setError(null);
    try {
      await openMediaItem(item, libraryId, src);
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
    }
  }

  async function handleOpenSelectedItems() {
    const libraryId = mediaLibraryStore.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot open selected media without a library");
    }
    const itemIds = mediaSelectionState.selectedMediaItemIds();
    if (itemIds.length === 0) {
      return;
    }
    mediaUiStore.setError(null);
    try {
      for (const [index, itemId] of itemIds.entries()) {
        const item = mediaItemsStore.itemsById().get(itemId);
        if (!item) {
          throw new Error(`selected media item not found: ${itemId}`);
        }
        await openMediaItem(item, libraryId, null, index === 0 ? "replace" : "append");
      }
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
    }
  }

  async function handleApplyPresetToSelected(name: string) {
    const libraryId = mediaLibraryStore.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot apply a preset without a selected library");
    }
    const itemIds = mediaSelectionState.selectedMediaItemIds();
    if (itemIds.length === 0) {
      throw new Error("select at least one image to apply a preset");
    }
    mediaUiStore.setShowApplyPresetMenu(false);
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    mediaUiStore.setMediaActionStatus(
      `Applying ${name} to ${itemIds.length} image${itemIds.length > 1 ? "s" : ""}...`,
    );
    try {
      const items = selectedItems();
      const hasPeer = items.some((item) => item.kind === "peer");
      const isTauri = isTauriRuntime();
      if (isTauri && !hasPeer) {
        const localItems = items.filter(
          (item): item is LocalMediaItem => item.kind === "local",
        );
        const batchItems = localItems.map((item) => ({
          path: item.path,
          fingerprint: item.fingerprint,
        }));
        const count = await mediaBatchStore.applyPresetSnapshot(batchItems, name);
        mediaUiStore.setMediaActionStatus(
          `Applied ${name} and saved ${count} snapshot${count > 1 ? "s" : ""}`,
        );
      } else {
        for (const [index, item] of items.entries()) {
          if (item.kind === "peer") {
            const picture = {
              id: item.id,
              name: item.name,
              modified_at: item.modifiedAt,
              has_snapshots: item.metadata.hasSnapshots,
              latest_snapshot_id: item.metadata.latestSnapshotId,
            };
            await useOpenImage().openPeer(item.peerId, picture);
            await layerOps.applyPresetSnapshot(name, null);
          } else {
            await useOpenImage().open(item.path);
            await layerOps.applyPresetSnapshot(name, item.path);
          }
          mediaUiStore.setMediaActionStatus(
            `Applying ${name}... (${index + 1}/${items.length})`,
          );
        }
        mediaUiStore.setMediaActionStatus(
          `Applied ${name} and saved ${items.length} snapshot${items.length > 1 ? "s" : ""}`,
        );
      }
      await mediaItemsStore.refetchItems();
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
      mediaUiStore.setMediaActionStatus(null);
    } finally {
      mediaUiStore.setIsSubmitting(false);
    }
  }

  async function handleClearEditsForSelected() {
    const libraryId = mediaLibraryStore.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot clear edits without a selected library");
    }
    const itemIds = mediaSelectionState.selectedMediaItemIds();
    if (itemIds.length === 0) {
      throw new Error("select at least one image to clear edits");
    }
    mediaUiStore.setShowApplyPresetMenu(false);
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    mediaUiStore.setMediaActionStatus(
      `Clearing edits for ${itemIds.length} image${itemIds.length > 1 ? "s" : ""}...`,
    );
    try {
      const items = selectedItems();
      const isTauri = isTauriRuntime();
      if (isTauri) {
        const paths = items.flatMap((item) => (item.kind === "local" ? [item.path] : []));
        const count = await mediaBatchStore.clearEdits(paths);
        mediaUiStore.setMediaActionStatus(
          `Cleared edits for ${count} image${count > 1 ? "s" : ""}`,
        );
      } else {
        mediaUiStore.setMediaActionStatus("Clear edits is only supported in the native app");
      }
      await mediaItemsStore.refetchItems();
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
      mediaUiStore.setMediaActionStatus(null);
    } finally {
      mediaUiStore.setIsSubmitting(false);
    }
  }

  async function handleDeleteSelectedItems() {
    if (!mediaLibraryStore.canWriteSelectedLibrary()) {
      throw new Error("selected library is readonly");
    }
    const itemIds = mediaSelectionState.selectedMediaItemIds();
    if (itemIds.length === 0) {
      return;
    }
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    try {
      for (const itemId of itemIds) {
        const item = mediaItemsStore.itemsById().get(itemId);
        if (!item) {
          throw new Error(`selected media item not found: ${itemId}`);
        }
        if (item.kind !== "local") {
          throw new Error(`media item is not deletable: ${itemId}`);
        }
        await mediaItemsStore.deleteMediaLibraryItem(item.path);
      }
      mediaSelectionState.setSelectedMediaItemIds([]);
      await mediaItemsStore.refetchItems();
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
    } finally {
      mediaUiStore.setIsSubmitting(false);
    }
  }

  async function handleExportSelected() {
    const libraryId = mediaLibraryStore.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot export without a selected library");
    }
    const itemIds = mediaSelectionState.selectedMediaItemIds();
    if (itemIds.length === 0) {
      throw new Error("select at least one image to export");
    }
    const targetDir = await pickDirectory();
    if (!targetDir || typeof targetDir !== "string") {
      return;
    }
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    mediaUiStore.setMediaActionStatus(
      `Exporting ${itemIds.length} image${itemIds.length > 1 ? "s" : ""}...`,
    );
    try {
      const localItems = selectedItems().filter((item) => item.kind === "local");
      if (localItems.length === 0) {
        throw new Error("export is only supported for local images");
      }
      const isTauri = isTauriRuntime();
      if (!isTauri) {
        mediaUiStore.setMediaActionStatus("Export is only supported in the native app");
        return;
      }
      const batchItems = localItems.map((item) => ({
        path: item.path,
        fingerprint: item.fingerprint,
        name: item.name,
      }));
      const count = await mediaBatchStore.exportImages(batchItems, targetDir);
      mediaUiStore.setMediaActionStatus(
        `Exported ${count} image${count > 1 ? "s" : ""} to ${targetDir}`,
      );
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
      mediaUiStore.setMediaActionStatus(null);
    } finally {
      mediaUiStore.setIsSubmitting(false);
    }
  }

  return {
    handleOpenItem,
    handleOpenSelectedItems,
    handleApplyPresetToSelected,
    handleClearEditsForSelected,
    handleDeleteSelectedItems,
    handleExportSelected,
  };
}
