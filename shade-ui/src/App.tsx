import {
  createEffect,
  createMemo,
  createSignal,
  type Component,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import backSvg from "./assets/icons/back.svg?raw";
import { ActionButton } from "./components/ActionButton";
import { CollectionSidebar } from "./components/media-view/CollectionSidebar";
import { LibrarySelector } from "./components/media-view/LibrarySelector";
import { MobileMediaSearch } from "./components/media-view/MobileMediaSearch";
import {
  PictureGrid,
  PICTURE_GRID_ZOOM_LEVELS,
} from "./components/media-view/PictureGrid";
import { SelectionBar } from "./components/media-view/SelectionBar";
import { UploadDropOverlay } from "./components/media-view/UploadDropOverlay";
import { StatusPanel } from "./components/StatusPanel";
import { Toast } from "./components/Toast";
import { Toolbar } from "./components/Toolbar";
import { setState, showMediaView, state } from "./utils/editor-store";
import { useEdgeSwipe } from "./utils/use-edge-swipe";
import { useKeybinds } from "./utils/use-keybinds";
import {
  mediaCollectionsStore,
  mediaItemsStore,
  mediaLibraryStore,
  mediaUiStore,
} from "./utils/media-stores";
import { mediaSelectionStore } from "./utils/use-media-selection";
import { useMediaViewActions } from "./utils/use-media-view-actions";
import { useNavigationHistory } from "./utils/use-navigation-history";
import { actions, type ActionContext } from "./utils/actions";
import { checkWebGPU } from "./utils/webgpu-check";
import { Viewport } from "./components/Viewport";
import { Inspector } from "./components/Inspector";
import { useEditorActions } from "./utils/use-editor-actions";
import { useMediaLibraryList } from "./utils/use-media-library-list";
import { useMediaItemActions } from "./utils/use-media-item-actions";
import { Button } from "./components/Button";
import {
  filterMediaItemsByFilename,
  type LibraryEntry,
  mediaItemKey,
  normalizeFilenameFilter,
} from "./components/media-view/media-utils";

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

const AddLibraryEmptyState: Component<{
  isSubmitting: boolean;
  onAddLibrary: () => void;
}> = (props) => (
  <div class="media-scroll relative flex-1 min-h-0 overflow-y-auto p-4 touch-mobile:p-1">
    <div class="mx-auto flex max-w-md flex-col items-center gap-3 px-6 py-8 text-center">
      <div class="space-y-1">
        <p class="text-[11px] font-semibold uppercase tracking-[0.03em] text-[var(--text-subtle)]">
          Media Library
        </p>
        <h2 class="text-lg font-semibold text-[var(--text)]">
          Add your first library
        </h2>
      </div>
      <p class="max-w-sm text-sm leading-6 text-[var(--text-dim)]">
        Pick a folder with your images. Shade will index it and show it here in the
        media view.
      </p>
      <Button
        type="button"
        class="h-8 rounded-md border border-[var(--border-medium)] bg-[var(--surface)] px-3 text-[11px] font-semibold uppercase tracking-[0.03em] text-[var(--text-muted)] transition-colors hover:border-[var(--border-active)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[var(--border-active)] disabled:opacity-40"
        disabled={props.isSubmitting}
        onClick={props.onAddLibrary}
      >
        Add Library
      </Button>
      <p class="text-xs text-[var(--text-faint)]">
        You can also use the + button in the library bar.
      </p>
    </div>
  </div>
);

const OfflineLibraryState: Component = () => (
  <div class="@container relative flex-1 min-h-0">
    <div class="media-scroll absolute inset-0 overflow-y-auto p-4 touch-mobile:p-1 @max-[140px]:px-2 @max-[140px]:py-3">
      <div class="mx-auto flex max-w-md flex-col items-center gap-4 rounded-xl px-6 py-8 text-center text-sm @max-[140px]:mx-1 @max-[140px]:text-xs">
        <div class="flex h-14 w-14 items-center justify-center rounded-2xl border border-[var(--border-medium)] bg-[var(--surface)] text-[var(--text-muted)]">
          <svg
            viewBox="0 0 24 24"
            aria-hidden="true"
            class="h-7 w-7"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M4 7.5A2.5 2.5 0 0 1 6.5 5h11A2.5 2.5 0 0 1 20 7.5v9A2.5 2.5 0 0 1 17.5 19h-11A2.5 2.5 0 0 1 4 16.5v-9Z" />
            <path d="M7.5 14.5 10 12l2 2 2-2 2.5 2.5" />
            <path d="M8 9.5h.01" />
            <path d="M5 19 19 5" />
          </svg>
        </div>
        <div class="space-y-1">
          <h2 class="text-sm font-semibold text-[var(--text)]">
            This library is currently offline
          </h2>
          <p class="max-w-sm text-sm leading-6 text-[var(--text-dim)]">
            Reconnect it to browse the images that are already cached.
          </p>
        </div>
      </div>
    </div>
  </div>
);

const LibraryScanState: Component<{
  availableItemCount: number;
  itemsLoading: boolean;
}> = (props) => (
  <div class="@container relative flex-1 min-h-0">
    <div class="media-scroll absolute inset-0 overflow-y-auto p-4 touch-mobile:p-1 @max-[140px]:px-2 @max-[140px]:py-3">
      <div class="mx-auto flex max-w-md flex-col items-center gap-4 rounded-xl px-6 py-8 text-center text-sm @max-[140px]:mx-1 @max-[140px]:text-xs">
        <div class="flex h-14 w-14 items-center justify-center rounded-2xl text-[var(--text-muted)]">
          <div class="relative h-8 w-8 animate-spin rounded-full border-2 border-[var(--border-medium)] border-t-[var(--text-muted)]" />
        </div>
        <div class="space-y-1">
          <h2 class="text-sm font-semibold text-[var(--text)]">
            {props.availableItemCount > 0
              ? `Found ${props.availableItemCount.toLocaleString()} images...`
              : "Scanning library..."}
          </h2>
          <p class="max-w-sm text-sm leading-6 text-[var(--text-dim)]">
            {props.itemsLoading
              ? "Loading your library."
              : "Indexing images in this library. This may take a while for large or remote libraries."}
          </p>
        </div>
      </div>
    </div>
  </div>
);

const EmptyLibraryState: Component<{
  filenameFilter?: string;
  selectedLibrary: LibraryEntry | null;
}> = (props) => (
  <div class="@container relative flex-1 min-h-0">
    <div class="media-scroll absolute inset-0 overflow-y-auto p-4 touch-mobile:p-1 @max-[140px]:px-2 @max-[140px]:py-3">
      <div class="px-3 py-4 text-sm text-[var(--text-faint)] @max-[140px]:mx-1 @max-[140px]:text-xs">
        {(props.filenameFilter ?? "").trim().length > 0
          ? `No media match "${(props.filenameFilter ?? "").trim()}".`
          : `No images found in ${props.selectedLibrary?.name ?? "this library"}.`}
      </div>
    </div>
  </div>
);

const MediaLibraryView: Component<{
  selectedLibrary: typeof mediaLibraryStore.selectedLibrary;
}> = (props) => {
  const [filenameFilter, setFilenameFilter] = createSignal("");
  const [pictureGridZoomIndex, setPictureGridZoomIndex] = createSignal(3);
  const { addMediaLibrary, pickDirectory } = useMediaLibraryList();
  const itemActions = useMediaItemActions();
  const handleMediaEdgeSwipe = useEdgeSwipe({
    onSwipe: () => mediaCollectionsStore.setMobileSidebarOpen(true),
  });
  const normalizedFilenameFilter = createMemo(() =>
    normalizeFilenameFilter(filenameFilter()),
  );
  const visibleItems = createMemo(() =>
    filterMediaItemsByFilename(
      mediaItemsStore.displayedItems(),
      normalizedFilenameFilter(),
    ),
  );
  const shouldShowLibraryScanState = createMemo(
    () => mediaItemsStore.itemsLoading() || !mediaItemsStore.isLibraryScanComplete(),
  );
  const visibleItemIds = createMemo(() => visibleItems().map(mediaItemKey));
  const canZoomOut = createMemo(() => pictureGridZoomIndex() > 0);
  const canZoomIn = createMemo(
    () => pictureGridZoomIndex() < PICTURE_GRID_ZOOM_LEVELS.length - 1,
  );
  const zoomPictureGridOut = () =>
    setPictureGridZoomIndex((index) => Math.max(0, index - 1));
  const zoomPictureGridIn = () =>
    setPictureGridZoomIndex((index) =>
      Math.min(PICTURE_GRID_ZOOM_LEVELS.length - 1, index + 1),
    );

  async function withSubmitting(fn: () => Promise<void>) {
    if (mediaUiStore.isSubmitting()) return;
    mediaUiStore.setIsSubmitting(true);
    mediaUiStore.setError(null);
    try {
      await fn();
    } catch (err) {
      mediaUiStore.setError(toErrorMessage(err));
    } finally {
      mediaUiStore.setIsSubmitting(false);
    }
  }

  async function handleAddLibrary() {
    await withSubmitting(async () => {
      const selectedPath = await pickDirectory();
      if (selectedPath === null) return;
      const library = await addMediaLibrary(selectedPath);
      await mediaLibraryStore.refetchLibraries();
      mediaLibraryStore.setSelectedLibraryId(library.id);
      await mediaItemsStore.refetchItems();
    });
  }

  onMount(() => {
    const mediaLibrarySelected = (ctx: ActionContext) =>
      ctx.currentView === "media" && ctx.selectedLibraryId !== null;
    actions.register({
      id: "media.select-all",
      title: "Select All Images",
      group: "Media",
      when: mediaLibrarySelected,
      run: () => {
        const ids = visibleItemIds();
        mediaSelectionStore.setSelectedMediaItemIds(ids);
        if (!mediaSelectionStore.focusedItemId() && ids.length > 0) {
          mediaSelectionStore.setFocusedItemId(ids[0]);
        }
      },
    });
    actions.register({
      id: "media.zoom-in",
      title: "Zoom In",
      group: "Media",
      when: mediaLibrarySelected,
      run: () => {
        zoomPictureGridIn();
      },
    });
    actions.register({
      id: "media.zoom-out",
      title: "Zoom Out",
      group: "Media",
      when: mediaLibrarySelected,
      run: () => {
        zoomPictureGridOut();
      },
    });

    onCleanup(() => {
      for (const id of [
        "media.select-all",
        "media.zoom-in",
        "media.zoom-out",
      ]) {
        actions.unregister(id);
      }
    });
  });

  return (
    <section class="mobile-slider-fade outline-none relative transition-opacity duration-150 flex flex-1 flex-col overflow-hidden pt-0 touch-compact:pt-[calc(env(safe-area-inset-top)+3.5rem)]">
      <UploadDropOverlay />

      <div class="flex border-b border-[var(--border)] px-4 py-4 touch-mobile:px-4">
        <LibrarySelector
          filenameFilter={filenameFilter()}
          setFilenameFilter={setFilenameFilter}
          canZoomIn={canZoomIn()}
          canZoomOut={canZoomOut()}
          onZoomIn={zoomPictureGridIn}
          onZoomOut={zoomPictureGridOut}
        />
      </div>

      <div class="relative flex-1 min-h-0 flex" onTouchStart={handleMediaEdgeSwipe}>
        <Show when={props.selectedLibrary()}>
          <CollectionSidebar />
        </Show>
        <div class="relative flex-1 min-h-0 flex flex-col">
          <Show when={mediaLibraryStore.hasLibraries()} fallback={
            <AddLibraryEmptyState
              isSubmitting={mediaUiStore.isSubmitting()}
              onAddLibrary={() => void handleAddLibrary()}
            />
          }>
            <Show
              when={visibleItems().length > 0}
              fallback={
                <Show
                  when={!mediaLibraryStore.selectedLibraryIsOffline()}
                  fallback={<OfflineLibraryState />}
                >
                  <Show
                    when={!shouldShowLibraryScanState()}
                    fallback={
                      <LibraryScanState
                        availableItemCount={mediaItemsStore.availableItemCount()}
                        itemsLoading={mediaItemsStore.itemsLoading()}
                      />
                    }
                  >
                    <EmptyLibraryState
                      filenameFilter={filenameFilter()}
                      selectedLibrary={mediaLibraryStore.selectedLibrary()}
                    />
                  </Show>
                </Show>
              }
            >
              <PictureGrid
                zoomIndex={pictureGridZoomIndex()}
                activeMediaItemId={mediaItemsStore.activeMediaItemId()}
                items={visibleItems()}
                selectedMediaItemIdSet={mediaSelectionStore.selectedMediaItemIdSet()}
                focusedItemId={mediaSelectionStore.focusedItemId()}
                onOpenItem={(item, src) => {
                  const libraryId = mediaLibraryStore.selectedLibraryId();
                  if (!libraryId) {
                    throw new Error("selected library is required");
                  }
                  void itemActions.handleOpenItem(item, libraryId, src);
                }}
                onToggleSelection={mediaSelectionStore.toggleMediaSelection}
                onRangeSelect={mediaSelectionStore.rangeSelectMedia}
                onFocusItem={(id) => {
                  mediaSelectionStore.setFocusedItemId(id);
                }}
              />
            </Show>
          </Show>
        </div>
      </div>

      <div class="flex flex-col gap-2 border-t border-[var(--border)] px-4 touch-mobile:hidden lg:px-6">
        <SelectionBar />
      </div>

      <Show when={props.selectedLibrary()}>
        <MobileMediaSearch
          filenameFilter={filenameFilter()}
          setFilenameFilter={setFilenameFilter}
        />
      </Show>
    </section>
  );
};

const EditorMediaStrip: Component = () => {
  const itemActions = useMediaItemActions();
  const shouldShowLibraryScanState = createMemo(
    () => mediaItemsStore.itemsLoading() || !mediaItemsStore.isLibraryScanComplete(),
  );

  return (
    <section class="mobile-slider-fade outline-none relative transition-opacity duration-150 flex w-[112px] shrink-0 flex-col border-r border-[var(--border)] bg-[var(--panel-bg)] touch-compact:hidden">
      <div class="px-2 pt-2 pb-1 w-full flex">
        <ActionButton
          class="w-full"
          label="Back"
          icon={backSvg}
          onClick={() => showMediaView()}
        />
      </div>

      <div class="relative flex-1 min-h-0 flex">
        <div class="relative flex-1 min-h-0 flex flex-col">
          <Show
            when={mediaLibraryStore.hasLibraries()}
            fallback={
              <div class="media-scroll relative flex-1 min-h-0 overflow-y-auto px-2 py-3">
                <div class="px-3 py-4 text-sm text-[var(--text-faint)] mx-1 text-xs">
                  Open the media view to add your first library.
                </div>
              </div>
            }
          >
            <Show
              when={mediaItemsStore.displayedItems().length > 0}
              fallback={
                <Show
                  when={!mediaLibraryStore.selectedLibraryIsOffline()}
                  fallback={<OfflineLibraryState />}
                >
                  <Show
                    when={!shouldShowLibraryScanState()}
                    fallback={
                      <LibraryScanState
                        availableItemCount={mediaItemsStore.availableItemCount()}
                        itemsLoading={mediaItemsStore.itemsLoading()}
                      />
                    }
                  >
                    <EmptyLibraryState selectedLibrary={mediaLibraryStore.selectedLibrary()} />
                  </Show>
                </Show>
              }
            >
              <PictureGrid
                zoomIndex={3}
                activeMediaItemId={mediaItemsStore.activeMediaItemId()}
                items={mediaItemsStore.displayedItems()}
                selectedMediaItemIdSet={mediaSelectionStore.selectedMediaItemIdSet()}
                focusedItemId={mediaSelectionStore.focusedItemId()}
                onOpenItem={(item, src) => {
                  const libraryId = mediaLibraryStore.selectedLibraryId();
                  if (!libraryId) {
                    throw new Error("selected library is required");
                  }
                  void itemActions.handleOpenItem(item, libraryId, src);
                }}
                onToggleSelection={mediaSelectionStore.toggleMediaSelection}
                onRangeSelect={mediaSelectionStore.rangeSelectMedia}
                onFocusItem={(id) => {
                  mediaSelectionStore.setFocusedItemId(id);
                }}
              />
            </Show>
          </Show>
        </div>
      </div>
    </section>
  );
};

const App: Component = () => {
  const displayedMediaViewError = createMemo(() => {
    if (mediaLibraryStore.selectedLibraryIsOffline()) {
      return null;
    }
    const current = mediaItemsStore.items();
    if (
      current &&
      current.libraryId === mediaLibraryStore.selectedLibraryId() &&
      current.error
    ) {
      return current.error;
    }
    return mediaUiStore.error();
  });

  createEffect(() => {
    mediaLibraryStore.selectedLibraryId();
    mediaSelectionStore.setSelectedMediaItemIds([]);
  });

  createEffect(() => {
    if (state.currentView !== "media" || !mediaLibraryStore.selectedLibraryId()) {
      return;
    }
    void mediaItemsStore.refetchItems();
  });

  useNavigationHistory();
  useKeybinds();

  useMediaViewActions();
  useEditorActions();

  onMount(async () => {
    const webgpu = await checkWebGPU();
    setState({
      webgpuAvailable: webgpu.available,
      webgpuReason: webgpu.available ? null : (webgpu.reason ?? "WebGPU unavailable"),
    });
  });

  return (
    <div class="bg-surface-background relative flex h-screen w-screen select-none flex-col overflow-hidden text-[var(--text)]">
      <Toolbar />
      <div class="flex min-h-0 flex-1">
        <Show
          when={state.currentView === "editor"}
          fallback={<MediaLibraryView selectedLibrary={mediaLibraryStore.selectedLibrary} />}
        >
          <EditorMediaStrip />
        </Show>

        <Show when={state.currentView === "editor"}>
          <div class="flex min-h-0 flex-1 flex-row touch-compact:flex-col">
            <Viewport />
            <Inspector />
          </div>
        </Show>
      </div>
      <StatusPanel
        mediaViewActionStatus={mediaUiStore.mediaActionStatus}
        mediaViewError={displayedMediaViewError}
      />
      <Toast />
    </div>
  );
};

export default App;
