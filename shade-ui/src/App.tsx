import {
  type Accessor,
  type Component,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { MediaCancelSelection } from "./actions/media-cancel-selection";
import { MediaSelectAll } from "./actions/media-select-all";
import { MediaNextLibrary, MediaPreviousLibrary } from "./actions/media-switch-library";
import { MediaToggleSelection } from "./actions/media-toggle-selection";
import { MediaZoomIn, MediaZoomOut } from "./actions/media-zoom";
import backSvg from "./assets/icons/back.svg?raw";
import { ActionButton } from "./components/ActionButton";
import { Button } from "./components/Button";
import { Inspector } from "./components/Inspector";
import { CollectionDragIndicator } from "./components/media-view/CollectionDragIndicator";
import { CollectionSidebar } from "./components/media-view/CollectionSidebar";
import { LibrarySelector } from "./components/media-view/LibrarySelector";
import { MobileMediaSearch } from "./components/media-view/MobileMediaSearch";
import { PictureGrid } from "./components/media-view/PictureGrid";
import { SelectionBar } from "./components/media-view/SelectionBar";
import { UploadDropOverlay } from "./components/media-view/UploadDropOverlay";
import { StatusPanel } from "./components/StatusPanel";
import { Toast } from "./components/Toast";
import { Toolbar } from "./components/Toolbar";
import { Viewport } from "./components/Viewport";
import { actions } from "./utils/actions";
import { setState, showMediaView, state } from "./utils/editor-store";
import {
  filterMediaItemsByFilename,
  type LibraryEntry,
  normalizeFilenameFilter,
} from "./utils/media-utils";
import { useEdgeSwipe } from "./utils/use-edge-swipe";
import { useEditorActions } from "./utils/use-editor-actions";
import { useKeybinds } from "./utils/use-keybinds";
import { useMediaItemActions } from "./utils/use-media-item-actions";
import { useMediaItems } from "./utils/use-media-items";
import { useMediaLibrary } from "./utils/use-media-library";
import { useMediaLibraryList } from "./utils/use-media-library-list";
import { useMediaSelection } from "./utils/use-media-selection";
import { useMediaUi } from "./utils/use-media-ui";
import { useNavigationHistory } from "./utils/use-navigation-history";
import { checkWebGPU } from "./utils/webgpu-check";

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

const AddLibraryEmptyState: Component<{
  isSubmitting: boolean;
  onAddLibrary: () => void;
}> = (props) => (
  <div class="media-scroll relative flex-1 min-h-0 overflow-y-auto p-2xs touch-mobile:p-5xs">
    <div class="mx-auto flex max-w-md flex-col items-center gap-3xs px-s py-m text-center">
      <div class="space-y-5xs">
        <p class="type-control text-(--style-base-text-faint)">
          Media Library
        </p>
        <h2 class="text-lg font-semibold text-(--style-base-text)">Add your first library</h2>
      </div>
      <p class="max-w-sm text-sm leading-6 text-(--style-base-text-faint)">
        Pick a folder with your images. Shade will index it and show it here in the media
        view.
      </p>
      <Button
        type="button"
        class="h-8 rounded-md border border-(--style-base-border) bg-(--style-base-surface) px-3xs type-control text-(--style-base-text-muted) transition-colors hover:border-(--style-base-border-active) hover:bg-(--style-base-surface-hover) hover:text-(--style-base-text) focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-base-border-active) disabled:opacity-40"
        disabled={props.isSubmitting}
        onClick={props.onAddLibrary}
      >
        Add Library
      </Button>
      <p class="text-xs text-(--style-base-text-faint)">
        You can also use the + button in the library bar.
      </p>
    </div>
  </div>
);

const OfflineLibraryState: Component = () => (
  <div class="@container relative flex-1 min-h-0">
    <div class="media-scroll absolute inset-0 overflow-y-auto p-2xs touch-mobile:p-5xs @max-[140px]:px-4xs @max-[140px]:py-3xs">
      <div class="mx-auto flex max-w-md flex-col items-center gap-2xs rounded-xl px-s py-m text-center text-sm @max-[140px]:mx-5xs @max-[140px]:text-xs">
        <div class="flex h-14 w-14 items-center justify-center rounded-2xl border border-(--style-base-border) bg-(--style-base-surface) text-(--style-base-text-muted)">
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
        <div class="space-y-5xs">
          <h2 class="text-sm font-semibold text-(--style-base-text)">
            This library is currently offline
          </h2>
          <p class="max-w-sm text-sm leading-6 text-(--style-base-text-faint)">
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
    <div class="media-scroll absolute inset-0 overflow-y-auto p-2xs touch-mobile:p-5xs @max-[140px]:px-4xs @max-[140px]:py-3xs">
      <div class="mx-auto flex max-w-md flex-col items-center gap-2xs rounded-xl px-s py-m text-center text-sm @max-[140px]:mx-5xs @max-[140px]:text-xs">
        <div class="flex h-14 w-14 items-center justify-center rounded-2xl text-(--style-base-text-muted)">
          <div class="relative h-8 w-8 animate-spin rounded-full border-2 border-(--style-base-border) border-t-text-muted" />
        </div>
        <div class="space-y-5xs">
          <h2 class="text-sm font-semibold text-(--style-base-text)">
            {props.availableItemCount > 0
              ? `Found ${props.availableItemCount.toLocaleString()} images...`
              : "Scanning library..."}
          </h2>
          <p class="max-w-sm text-sm leading-6 text-(--style-base-text-faint)">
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
    <div class="media-scroll absolute inset-0 overflow-y-auto p-2xs touch-mobile:p-5xs @max-[140px]:px-4xs @max-[140px]:py-3xs">
      <div class="px-3xs py-2xs text-sm text-(--style-base-text-faint) @max-[140px]:mx-5xs @max-[140px]:text-xs">
        {(props.filenameFilter ?? "").trim().length > 0
          ? `No media match "${(props.filenameFilter ?? "").trim()}".`
          : `No images found in ${props.selectedLibrary?.name ?? "this library"}.`}
      </div>
    </div>
  </div>
);

const MediaLibraryView: Component<{
  selectedLibrary: Accessor<LibraryEntry | null>;
}> = (props) => {
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const mediaSelection = useMediaSelection();
  const mediaUi = useMediaUi();
  const [filenameFilter, setFilenameFilter] = createSignal("");
  const { addMediaLibrary, pickDirectory } = useMediaLibraryList();
  const itemActions = useMediaItemActions();
  const handleMediaEdgeSwipe = useEdgeSwipe({
    onSwipe: () => mediaUi.setCollectionsMobileSidebarOpen(true),
  });
  const normalizedFilenameFilter = createMemo(() =>
    normalizeFilenameFilter(filenameFilter()),
  );
  const visibleItems = createMemo(() =>
    filterMediaItemsByFilename(mediaItems.displayedItems(), normalizedFilenameFilter()),
  );
  const shouldShowLibraryScanState = createMemo(
    () => mediaItems.itemsLoading() || !mediaItems.isLibraryScanComplete(),
  );

  async function withSubmitting(fn: () => Promise<void>) {
    if (mediaUi.isSubmitting()) return;
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    try {
      await fn();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
    } finally {
      mediaUi.setIsSubmitting(false);
    }
  }

  async function handleAddLibrary() {
    await withSubmitting(async () => {
      const selectedPath = await pickDirectory();
      if (selectedPath === null) return;
      const library = await addMediaLibrary(selectedPath);
      await mediaLibrary.refetchLibraries();
      mediaLibrary.setSelectedLibraryId(library.id);
      await mediaItems.refetchItems();
    });
  }

  return (
    <section
      class={`mobile-slider-fade outline-none relative transition-opacity duration-150 flex flex-1 flex-col overflow-hidden pt-0 ${
        state.artboards.length > 0
          ? "touch-compact:pt-[calc(env(safe-area-inset-top)+3.5rem)]"
          : "touch-compact:pt-[env(safe-area-inset-top)]"
      }`}
    >
      <div class="flex border-b border-(--style-base-border) px-2xs py-2xs touch-mobile:px-2xs">
        <LibrarySelector
          filenameFilter={filenameFilter()}
          setFilenameFilter={setFilenameFilter}
          canZoomIn={mediaUi.canZoomPictureGridIn()}
          canZoomOut={mediaUi.canZoomPictureGridOut()}
          onZoomIn={mediaUi.zoomPictureGridIn}
          onZoomOut={mediaUi.zoomPictureGridOut}
        />
      </div>

      <div class="relative flex-1 min-h-0 flex" onTouchStart={handleMediaEdgeSwipe}>
        <Show when={props.selectedLibrary()}>
          <CollectionSidebar />
        </Show>
        <div class="relative flex-1 min-h-0 flex flex-col">
          <UploadDropOverlay />
          <SelectionBar />
          <Show
            when={mediaLibrary.hasLibraries()}
            fallback={
              <AddLibraryEmptyState
                isSubmitting={mediaUi.isSubmitting()}
                onAddLibrary={() => void handleAddLibrary()}
              />
            }
          >
            <Show
              when={visibleItems().length > 0}
              fallback={
                <Show
                  when={!mediaLibrary.selectedLibraryIsOffline()}
                  fallback={<OfflineLibraryState />}
                >
                  <Show
                    when={!shouldShowLibraryScanState()}
                    fallback={
                      <LibraryScanState
                        availableItemCount={mediaItems.availableItemCount()}
                        itemsLoading={mediaItems.itemsLoading()}
                      />
                    }
                  >
                    <EmptyLibraryState
                      filenameFilter={filenameFilter()}
                      selectedLibrary={mediaLibrary.selectedLibrary()}
                    />
                  </Show>
                </Show>
              }
            >
              <PictureGrid
                zoomIndex={mediaUi.pictureGridZoomIndex()}
                activeMediaItemId={mediaItems.activeMediaItemId()}
                items={visibleItems()}
                selectedMediaItemIdSet={mediaSelection.selectedMediaItemIdSet()}
                focusedItemId={mediaSelection.focusedItemId()}
                onOpenItem={(item, src) => {
                  const libraryId = mediaLibrary.selectedLibraryId();
                  if (!libraryId) {
                    throw new Error("selected library is required");
                  }
                  void itemActions.handleOpenItem(item, libraryId, src);
                }}
                onToggleSelection={mediaSelection.toggleMediaSelection}
                onRangeSelect={mediaSelection.rangeSelectMedia}
                onFocusItem={(id) => {
                  mediaSelection.setFocusedItemId(id);
                }}
                onZoomDelta={mediaUi.zoomPictureGridBy}
              />
            </Show>
          </Show>
        </div>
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
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const mediaSelection = useMediaSelection();
  const itemActions = useMediaItemActions();
  const shouldShowLibraryScanState = createMemo(
    () => mediaItems.itemsLoading() || !mediaItems.isLibraryScanComplete(),
  );

  return (
    <section class="mobile-slider-fade outline-none relative transition-opacity duration-150 flex w-[112px] shrink-0 flex-col border-r border-(--style-base-border) bg-(--style-panel) touch-compact:hidden">
      <div class="px-4xs pt-4xs pb-5xs w-full flex">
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
            when={mediaLibrary.hasLibraries()}
            fallback={
              <div class="media-scroll relative flex-1 min-h-0 overflow-y-auto px-4xs py-3xs">
                <div class="px-3xs py-2xs text-sm text-(--style-base-text-faint) mx-5xs text-xs">
                  Open the media view to add your first library.
                </div>
              </div>
            }
          >
            <Show
              when={mediaItems.displayedItems().length > 0}
              fallback={
                <Show
                  when={!mediaLibrary.selectedLibraryIsOffline()}
                  fallback={<OfflineLibraryState />}
                >
                  <Show
                    when={!shouldShowLibraryScanState()}
                    fallback={
                      <LibraryScanState
                        availableItemCount={mediaItems.availableItemCount()}
                        itemsLoading={mediaItems.itemsLoading()}
                      />
                    }
                  >
                    <EmptyLibraryState selectedLibrary={mediaLibrary.selectedLibrary()} />
                  </Show>
                </Show>
              }
            >
              <PictureGrid
                zoomIndex={3}
                activeMediaItemId={mediaItems.activeMediaItemId()}
                items={mediaItems.displayedItems()}
                selectedMediaItemIdSet={mediaSelection.selectedMediaItemIdSet()}
                focusedItemId={mediaSelection.focusedItemId()}
                onOpenItem={(item, src) => {
                  const libraryId = mediaLibrary.selectedLibraryId();
                  if (!libraryId) {
                    throw new Error("selected library is required");
                  }
                  void itemActions.handleOpenItem(item, libraryId, src);
                }}
                onToggleSelection={mediaSelection.toggleMediaSelection}
                onRangeSelect={mediaSelection.rangeSelectMedia}
                onFocusItem={(id) => {
                  mediaSelection.setFocusedItemId(id);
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
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const mediaSelection = useMediaSelection();
  const mediaUi = useMediaUi();
  const displayedMediaViewError = createMemo(() => {
    if (mediaLibrary.selectedLibraryIsOffline()) {
      return null;
    }
    const current = mediaItems.items();
    if (
      current &&
      current.libraryId === mediaLibrary.selectedLibraryId() &&
      current.error
    ) {
      return current.error;
    }
    return mediaUi.error();
  });

  createEffect(() => {
    mediaLibrary.selectedLibraryId();
    mediaSelection.clearMediaSelection();
  });

  createEffect(() => {
    if (state.currentView !== "media" || !mediaLibrary.selectedLibraryId()) {
      return;
    }
    void mediaItems.refetchItems();
  });

  useNavigationHistory();
  useKeybinds();

  useEditorActions();

  const MEDIA_ACTION_IDS = [
    "media.select-all",
    "media.toggle-selection",
    "media.cancel-selection",
    "media.prev-library",
    "media.next-library",
    "media.zoom-in",
    "media.zoom-out",
  ];

  onMount(() => {
    actions.register(MediaSelectAll);
    actions.register(MediaToggleSelection);
    actions.register(MediaCancelSelection);
    actions.register(MediaPreviousLibrary);
    actions.register(MediaNextLibrary);
    actions.register(MediaZoomIn);
    actions.register(MediaZoomOut);

    onCleanup(() => {
      for (const id of MEDIA_ACTION_IDS) {
        actions.unregister(id);
      }
    });
  });

  onMount(async () => {
    const webgpu = await checkWebGPU();
    setState({
      webgpuAvailable: webgpu.available,
      webgpuReason: webgpu.available ? null : (webgpu.reason ?? "WebGPU unavailable"),
    });
  });

  // TODO: should happen on mobile
  // createEffect(() => {
  //   document.documentElement.style.setProperty(
  //     "--surface-opacity",
  //     isAdjustmentSliderActive() ? "0" : "1",
  //   );
  // });

  return (
    <div class="bg-(--style-base-surface-background) relative flex h-screen w-screen select-none flex-col overflow-hidden text-(--style-base-text)">
      <Toolbar />
      <div class="flex min-h-0 flex-1">
        <Show
          when={state.currentView === "editor"}
          fallback={<MediaLibraryView selectedLibrary={mediaLibrary.selectedLibrary} />}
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
        mediaViewActionStatus={mediaUi.mediaActionStatus}
        mediaViewError={displayedMediaViewError}
      />
      <CollectionDragIndicator />
      <Toast />
    </div>
  );
};

export default App;
