import { createRoot } from "solid-js";
import { openMediaItem } from "./media-utils";
import { isTauriRuntime } from "../utils";
import type { MediaItem } from "./use-library-items";
import { useBatchOperations } from "./use-batch-operations";
import { useLayerStack } from "./use-layer-stack";
import { useMediaLibraryList } from "./use-media-library-list";
import { useOpenImage } from "./use-open-image";
import { useMediaItems } from "./use-media-items";
import { useMediaLibrary } from "./use-media-library";
import { useMediaSelection } from "./use-media-selection";
import { useMediaUi } from "./use-media-ui";

const mediaBatchStore = createRoot(() => useBatchOperations());

type LocalMediaItem = Extract<MediaItem, { kind: "local" }>;

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function useMediaItemActions() {
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const mediaSelection = useMediaSelection();
  const mediaUi = useMediaUi();
  const layerOps = useLayerStack();
  const { pickDirectory } = useMediaLibraryList();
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
        mediaUi.setMediaActionStatus(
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
          mediaUi.setMediaActionStatus(
            `Applying ${name}... (${index + 1}/${items.length})`,
          );
        }
        mediaUi.setMediaActionStatus(
          `Applied ${name} and saved ${items.length} snapshot${items.length > 1 ? "s" : ""}`,
        );
      }
      await mediaItems.refetchItems();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
      mediaUi.setMediaActionStatus(null);
    } finally {
      mediaUi.setIsSubmitting(false);
    }
  }

  async function handleClearEditsForSelected() {
    const libraryId = mediaLibrary.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot clear edits without a selected library");
    }
    const itemIds = mediaSelection.selectedMediaItemIds();
    if (itemIds.length === 0) {
      throw new Error("select at least one image to clear edits");
    }
    mediaUi.setShowApplyPresetMenu(false);
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    mediaUi.setMediaActionStatus(
      `Clearing edits for ${itemIds.length} image${itemIds.length > 1 ? "s" : ""}...`,
    );
    try {
      const items = selectedItems();
      const isTauri = isTauriRuntime();
      if (isTauri) {
        const paths = items.flatMap((item) => (item.kind === "local" ? [item.path] : []));
        const count = await mediaBatchStore.clearEdits(paths);
        mediaUi.setMediaActionStatus(
          `Cleared edits for ${count} image${count > 1 ? "s" : ""}`,
        );
      } else {
        mediaUi.setMediaActionStatus("Clear edits is only supported in the native app");
      }
      await mediaItems.refetchItems();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
      mediaUi.setMediaActionStatus(null);
    } finally {
      mediaUi.setIsSubmitting(false);
    }
  }

  async function handleDeleteSelectedItems() {
    if (!mediaLibrary.canWriteSelectedLibrary()) {
      throw new Error("selected library is readonly");
    }
    const itemIds = mediaSelection.selectedMediaItemIds();
    if (itemIds.length === 0) {
      return;
    }
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    try {
      for (const itemId of itemIds) {
        const item = mediaItems.itemsById().get(itemId);
        if (!item) {
          throw new Error(`selected media item not found: ${itemId}`);
        }
        if (item.kind !== "local") {
          throw new Error(`media item is not deletable: ${itemId}`);
        }
        await mediaItems.deleteMediaLibraryItem(item.path);
      }
      mediaSelection.setSelectedMediaItemIds([]);
      await mediaItems.refetchItems();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
    } finally {
      mediaUi.setIsSubmitting(false);
    }
  }

  async function handleExportSelected() {
    const libraryId = mediaLibrary.selectedLibraryId();
    if (!libraryId) {
      throw new Error("cannot export without a selected library");
    }
    const itemIds = mediaSelection.selectedMediaItemIds();
    if (itemIds.length === 0) {
      throw new Error("select at least one image to export");
    }
    const targetDir = await pickDirectory();
    if (!targetDir || typeof targetDir !== "string") {
      return;
    }
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    mediaUi.setMediaActionStatus(
      `Exporting ${itemIds.length} image${itemIds.length > 1 ? "s" : ""}...`,
    );
    try {
      const localItems = selectedItems().filter((item) => item.kind === "local");
      if (localItems.length === 0) {
        throw new Error("export is only supported for local images");
      }
      const isTauri = isTauriRuntime();
      if (!isTauri) {
        mediaUi.setMediaActionStatus("Export is only supported in the native app");
        return;
      }
      const batchItems = localItems.map((item) => ({
        path: item.path,
        fingerprint: item.fingerprint,
        name: item.name,
      }));
      const count = await mediaBatchStore.exportImages(batchItems, targetDir);
      mediaUi.setMediaActionStatus(
        `Exported ${count} image${count > 1 ? "s" : ""} to ${targetDir}`,
      );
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
    handleClearEditsForSelected,
    handleDeleteSelectedItems,
    handleExportSelected,
  };
}
