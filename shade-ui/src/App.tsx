import { type Component, onMount, Show } from "solid-js";
import backSvg from "./assets/icons/back.svg?raw";
import { ActionButton } from "./components/ActionButton";
import { useCollections } from "./utils/use-collection-membership";
import { CollectionSidebar } from "./components/media-view/CollectionSidebar";
import { LibrarySelector } from "./components/media-view/LibrarySelector";
import { MobileMediaSearch } from "./components/media-view/MobileMediaSearch";
import { PictureGrid } from "./components/media-view/PictureGrid";
import { SelectionBar } from "./components/media-view/SelectionBar";
import { UploadDropOverlay } from "./components/media-view/UploadDropOverlay";
import { StatusPanel } from "./components/StatusPanel";
import { Toast } from "./components/Toast";
import { Toolbar } from "./components/Toolbar";
import { setState, showMediaView, state } from "./utils/editor-store";
import { useCurrentLibrary } from "./utils/use-current-library";
import { useEdgeSwipe } from "./utils/use-edge-swipe";
import { useKeybinds } from "./utils/use-keybinds";
import { createMemo, createSignal } from "solid-js";
import { provideMediaViewStore } from "./utils/media-view-store";
import { useBatchOperations } from "./utils/use-batch-operations";
import {
  provideCollectionMembershipStore,
  useCollectionMembership,
} from "./utils/use-collection-membership";
import { useLibrarySyncProgress } from "./utils/use-library-sync-progress";
import { useMediaItemsView } from "./utils/use-media-items-view";
import { useMediaItemActions } from "./utils/use-media-item-actions";
import { useMediaLibraryState } from "./utils/use-media-library-state";
import {
  provideMediaSelectionStore,
  useMediaSelection,
} from "./utils/use-media-selection";
import { useMediaViewEffects } from "./utils/use-media-view-effects";
import { useMediaViewActions } from "./utils/use-media-view-actions";
import { useMediaViewStatusSync } from "./utils/use-media-view-status-sync";
import { usePresetList } from "./utils/use-preset-list";
import { useNavigationHistory } from "./utils/use-navigation-history";
import { checkWebGPU } from "./utils/webgpu-check";
import { Viewport } from "./components/Viewport";
import { Inspector } from "./components/Inspector";
import { useEditorActions } from "./utils/use-editor-actions";

const MediaLibraryView: Component<{
  selectedLibrary: ReturnType<typeof useCurrentLibrary>;
}> = (props) => {
  const collections = useCollections();
  const handleMediaEdgeSwipe = useEdgeSwipe({
    onSwipe: () => collections.setMobileSidebarOpen(true),
  });

  return (
    <section class="mobile-slider-fade outline-none relative transition-opacity duration-150 flex flex-1 flex-col overflow-hidden pt-0 touch-compact:pt-[calc(env(safe-area-inset-top)+3.5rem)]">
      <UploadDropOverlay />

      <div class="flex border-b border-[var(--border)] px-4 py-4 touch-mobile:px-4">
        <LibrarySelector />
      </div>

      <div class="relative flex-1 min-h-0 flex" onTouchStart={handleMediaEdgeSwipe}>
        <Show when={props.selectedLibrary()}>
          <CollectionSidebar />
        </Show>
        <div class="relative flex-1 min-h-0 flex flex-col">
          <PictureGrid />
        </div>
      </div>

      <div class="flex flex-col gap-2 border-t border-[var(--border)] px-4 touch-mobile:hidden lg:px-6">
        <SelectionBar />
      </div>

      <Show when={props.selectedLibrary()}>
        <MobileMediaSearch />
      </Show>
    </section>
  );
};

const EditorMediaStrip: Component = () => (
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
        <PictureGrid />
      </div>
    </div>
  </section>
);

const App: Component = () => {
  const batchOps = useBatchOperations();
  const library = useMediaLibraryState();
  const { presets, refetch: refetchPresets } = usePresetList();
  const [isSubmitting, setIsSubmitting] = createSignal(false);
  const [showApplyPresetMenu, setShowApplyPresetMenu] = createSignal(false);
  const [mediaActionStatus, setMediaActionStatus] = createSignal<string | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const syncProgress = useLibrarySyncProgress();

  const collections = useCollectionMembership({
    selectedLibraryId: library.selectedLibraryId,
  });
  provideCollectionMembershipStore(collections);
  const mediaItems = useMediaItemsView({
    selectedLibraryId: library.selectedLibraryId,
    collections,
  });
  const displayedError = createMemo(() => {
    if (library.selectedLibraryIsOffline()) {
      return null;
    }
    const current = mediaItems.items();
    if (
      current &&
      current.libraryId === library.selectedLibraryId() &&
      current.error
    ) {
      return current.error;
    }
    return error();
  });

  const libraryStore = {
    selectedLibraryId: library.selectedLibraryId,
    setSelectedLibraryId: library.setSelectedLibraryId,
    selectedLibrary: library.selectedLibrary,
    libraryEntries: library.libraryEntries,
    refetchLibraries: library.refetchLibraries,
    hasLibraries: library.hasLibraries,
    selectedLibraryIsOffline: library.selectedLibraryIsOffline,
    canWriteSelectedLibrary: library.canWriteSelectedLibrary,
    shouldDeferEditorStripThumbnails: library.shouldDeferEditorStripThumbnails,
  };
  const mediaItemsStore = {
    activeFilenameFilter: mediaItems.activeFilenameFilter,
    activeMediaItemId: mediaItems.activeMediaItemId,
    availableItemCount: mediaItems.availableItemCount,
    displayedItems: mediaItems.displayedItems,
    flatItemIds: mediaItems.flatItemIds,
    isLibraryScanComplete: mediaItems.isLibraryScanComplete,
    itemsLoading: mediaItems.itemsLoading,
    itemsById: mediaItems.itemsById,
    refetchItems: mediaItems.refetchItems,
  };
  const mediaUiStore = {
    filenameFilter: mediaItems.filenameFilter,
    setFilenameFilter: mediaItems.setFilenameFilter,
    isSubmitting,
    setIsSubmitting,
    showApplyPresetMenu,
    setError,
    setMediaActionStatus,
    setShowApplyPresetMenu,
  };
  const presetStore = {
    presets,
    refetchPresets,
  };
  const mediaLibraryActions = {
    deleteMediaLibraryItem: mediaItems.deleteMediaLibraryItem,
    uploadMediaLibraryFile: mediaItems.uploadMediaLibraryFile,
    uploadMediaLibraryPath: mediaItems.uploadMediaLibraryPath,
    uploadMediaLibraryUrl: mediaItems.uploadMediaLibraryUrl,
    refreshLibraryIndex: library.refreshLibraryIndex,
  };

  provideMediaViewStore({
    ...libraryStore,
    ...mediaItemsStore,
    ...mediaUiStore,
    ...presetStore,
    ...mediaLibraryActions,
    batchOps,
  });

  const selection = useMediaSelection();
  provideMediaSelectionStore(selection);
  const itemActions = useMediaItemActions();
  useMediaViewActions({
    toggleMediaSelection: selection.toggleMediaSelection,
    navigateFocus: selection.navigateFocus,
    pasteEdits: itemActions.handleApplyPresetToSelected,
  });

  useMediaViewStatusSync({
    displayedError,
    mediaActionStatus,
  });
  useMediaViewEffects({
    selectedLibraryId: library.selectedLibraryId,
    selectedLibrary: library.selectedLibrary,
    selectedLibraryIsRefreshing: library.selectedLibraryIsRefreshing,
    items: mediaItems.items,
    normalizedFilenameFilter: mediaItems.normalizedFilenameFilter,
    refetchItems: mediaItems.refetchItems,
    refetchLibraries: library.refetchLibraries,
    syncLibrary: library.syncLibrary,
    syncProgress,
    setError,
    selection,
  });

  const selectedLibrary = useCurrentLibrary();

  useNavigationHistory();
  useKeybinds();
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
          fallback={<MediaLibraryView selectedLibrary={selectedLibrary} />}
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
      <StatusPanel />
      <Toast />
    </div>
  );
};

export default App;
