import { createEffect, on, onCleanup, onMount } from "solid-js";
import { isCameraLibrary } from "../components/media-view/media-utils";
import { actions, buildActionContext } from "./actions";
import { state } from "./editor-store";
import {
  mediaItemsStore,
  mediaLibraryStore,
  mediaUiStore,
} from "./media-stores";
import { mediaSelectionStore } from "./use-media-selection";
import { useLibrarySyncProgress } from "./use-library-sync-progress";

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function useMediaViewEffects() {
  const syncProgress = useLibrarySyncProgress();
  let isDisposed = false;

  function syncSelectedLibraryIfNeeded() {
    const library = mediaLibraryStore.selectedLibrary();
    if (!library || library.mode !== "sync" || syncProgress()) {
      return;
    }
    void mediaLibraryStore.syncLibrary(library.id).catch((err) => {
      mediaUiStore.setError(toErrorMessage(err));
    });
  }

  onMount(() => {
    const libraryRefreshTimer = window.setInterval(() => {
      void Promise.resolve(mediaLibraryStore.refetchLibraries()).catch(() => undefined);
      syncSelectedLibraryIfNeeded();
    }, 3000);
    onCleanup(() => {
      isDisposed = true;
      window.clearInterval(libraryRefreshTimer);
    });
  });

  createEffect(
    on(syncProgress, (current, prev) => {
      if (prev && !current) void mediaItemsStore.refetchItems();
    }),
  );

  createEffect(() => {
    mediaLibraryStore.selectedLibraryId();
    // actions.run("media.grid.reset-scroll", buildActionContext());
    mediaSelectionStore.setSelectedMediaItemIds([]);
  });

  createEffect(() => {
    mediaItemsStore.normalizedFilenameFilter();
    // actions.run("media.grid.reset-scroll", buildActionContext());
  });

  createEffect(() => {
    if (state.currentView !== "media" || !mediaLibraryStore.selectedLibraryId()) {
      return;
    }
    void mediaItemsStore.refetchItems();
  });

  createEffect(() => {
    const library = mediaLibraryStore.selectedLibrary();
    if (!library || !isCameraLibrary(library)) {
      return;
    }
    const current = mediaItemsStore.items();
    if (
      mediaItemsStore.items.loading ||
      !current ||
      current.libraryId !== library.id ||
      (current.isComplete && !mediaLibraryStore.selectedLibraryIsRefreshing())
    ) {
      return;
    }
    const timer = setTimeout(() => {
      if (isDisposed) {
        return;
      }
      void Promise.resolve(mediaItemsStore.refetchItems()).catch((error) => {
        mediaUiStore.setError(toErrorMessage(error));
      });
    }, 300);
    onCleanup(() => clearTimeout(timer));
  });

  createEffect(() => {
    const id = mediaSelectionStore.focusedItemId();
    if (!id || !mediaSelectionStore.keyboardNavActive()) return;
    actions.run("media.grid.scroll-focused-into-view", buildActionContext());
  });
}
