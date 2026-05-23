import { createRoot, createSignal, type Setter } from "solid-js";
import type { PresetInfo } from "../types";
import type { LibraryEntry } from "../components/media-view/media-utils";
import type { MediaItem } from "./use-library-items";
import { useBatchOperations } from "./use-batch-operations";
import { useCollectionMembership } from "./use-collection-membership";
import { useMediaItemsView } from "./use-media-items-view";
import { useMediaLibraryState } from "./use-media-library-state";
import { usePresetList } from "./use-preset-list";

export type MediaSelectionState = {
  selectedMediaItemIds: () => string[];
  setSelectedMediaItemIds: Setter<string[]>;
  keyboardNavActive: () => boolean;
  setKeyboardNavActive: Setter<boolean>;
  focusedItemId: () => string | null;
  setFocusedItemId: Setter<string | null>;
};

export type MediaUiStore = {
  isSubmitting: () => boolean;
  setIsSubmitting: Setter<boolean>;
  showApplyPresetMenu: () => boolean;
  setShowApplyPresetMenu: Setter<boolean>;
  error: () => string | null;
  setError: Setter<string | null>;
  mediaActionStatus: () => string | null;
  setMediaActionStatus: Setter<string | null>;
};

const stores = createRoot(() => {
  const mediaLibraryStore = useMediaLibraryState();
  const mediaCollectionsStore = useCollectionMembership({
    selectedLibraryId: mediaLibraryStore.selectedLibraryId,
  });
  const mediaItemsStore = useMediaItemsView({
    selectedLibraryId: mediaLibraryStore.selectedLibraryId,
    collections: mediaCollectionsStore,
  });
  const mediaPresetStore = usePresetList();
  const mediaBatchStore = useBatchOperations();

  const [isSubmitting, setIsSubmitting] = createSignal(false);
  const [showApplyPresetMenu, setShowApplyPresetMenu] = createSignal(false);
  const [mediaActionStatus, setMediaActionStatus] = createSignal<string | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const mediaUiStore: MediaUiStore = {
    isSubmitting,
    setIsSubmitting,
    showApplyPresetMenu,
    setShowApplyPresetMenu,
    error,
    setError,
    mediaActionStatus,
    setMediaActionStatus,
  };

  const [selectedMediaItemIds, setSelectedMediaItemIds] = createSignal<string[]>([]);
  const [keyboardNavActive, setKeyboardNavActive] = createSignal(false);
  const [focusedItemId, setFocusedItemId] = createSignal<string | null>(null);
  const mediaSelectionState: MediaSelectionState = {
    selectedMediaItemIds,
    setSelectedMediaItemIds,
    keyboardNavActive,
    setKeyboardNavActive,
    focusedItemId,
    setFocusedItemId,
  };

  return {
    mediaLibraryStore,
    mediaCollectionsStore,
    mediaItemsStore,
    mediaPresetStore,
    mediaBatchStore,
    mediaUiStore,
    mediaSelectionState,
  };
});

export const {
  mediaLibraryStore,
  mediaCollectionsStore,
  mediaItemsStore,
  mediaPresetStore,
  mediaBatchStore,
  mediaUiStore,
  mediaSelectionState,
} = stores;

export type MediaViewStore = {
  selectedLibraryId: () => string | null;
  setSelectedLibraryId: Setter<string | null>;
  selectedLibrary: () => LibraryEntry | null;
  libraryEntries: () => LibraryEntry[];
  refetchLibraries: () => unknown;
  activeFilenameFilter: () => string[];
  activeMediaItemId: () => string | null;
  availableItemCount: () => number;
  displayedItems: () => MediaItem[];
  filenameFilter: () => string;
  setFilenameFilter: Setter<string>;
  flatItemIds: () => string[];
  hasLibraries: () => boolean;
  isLibraryScanComplete: () => boolean;
  itemsLoading: () => boolean;
  itemsById: () => Map<string, MediaItem>;
  selectedLibraryIsOffline: () => boolean;
  shouldDeferEditorStripThumbnails: () => boolean;
  canWriteSelectedLibrary: () => boolean;
  isSubmitting: () => boolean;
  setIsSubmitting: Setter<boolean>;
  presets: () => PresetInfo[] | null | undefined;
  refetchPresets: () => unknown;
  showApplyPresetMenu: () => boolean;
  setError: Setter<string | null>;
  setMediaActionStatus: Setter<string | null>;
  setShowApplyPresetMenu: Setter<boolean>;
  deleteMediaLibraryItem: (path: string) => Promise<unknown>;
  uploadMediaLibraryFile: (
    libraryId: string,
    file: File,
    appendTimestampOnConflict?: boolean,
  ) => Promise<unknown>;
  uploadMediaLibraryPath: (libraryId: string, path: string) => Promise<unknown>;
  uploadMediaLibraryUrl: (
    libraryId: string,
    url: string,
    fileName: string,
  ) => Promise<unknown>;
  refreshLibraryIndex: (libraryId: string) => Promise<unknown>;
  refetchItems: () => unknown;
  batchOps: typeof mediaBatchStore;
} & MediaSelectionState;

export const mediaViewStore: MediaViewStore = {
  selectedLibraryId: mediaLibraryStore.selectedLibraryId,
  setSelectedLibraryId: mediaLibraryStore.setSelectedLibraryId,
  selectedLibrary: mediaLibraryStore.selectedLibrary,
  libraryEntries: mediaLibraryStore.libraryEntries,
  refetchLibraries: mediaLibraryStore.refetchLibraries,
  activeFilenameFilter: mediaItemsStore.activeFilenameFilter,
  activeMediaItemId: mediaItemsStore.activeMediaItemId,
  availableItemCount: mediaItemsStore.availableItemCount,
  displayedItems: mediaItemsStore.displayedItems,
  filenameFilter: mediaItemsStore.filenameFilter,
  setFilenameFilter: mediaItemsStore.setFilenameFilter,
  flatItemIds: mediaItemsStore.flatItemIds,
  hasLibraries: mediaLibraryStore.hasLibraries,
  isLibraryScanComplete: mediaItemsStore.isLibraryScanComplete,
  itemsLoading: mediaItemsStore.itemsLoading,
  itemsById: mediaItemsStore.itemsById,
  selectedLibraryIsOffline: mediaLibraryStore.selectedLibraryIsOffline,
  shouldDeferEditorStripThumbnails:
    mediaLibraryStore.shouldDeferEditorStripThumbnails,
  canWriteSelectedLibrary: mediaLibraryStore.canWriteSelectedLibrary,
  isSubmitting: mediaUiStore.isSubmitting,
  setIsSubmitting: mediaUiStore.setIsSubmitting,
  presets: mediaPresetStore.presets,
  refetchPresets: mediaPresetStore.refetch,
  showApplyPresetMenu: mediaUiStore.showApplyPresetMenu,
  setError: mediaUiStore.setError,
  setMediaActionStatus: mediaUiStore.setMediaActionStatus,
  setShowApplyPresetMenu: mediaUiStore.setShowApplyPresetMenu,
  deleteMediaLibraryItem: mediaItemsStore.deleteMediaLibraryItem,
  uploadMediaLibraryFile: mediaItemsStore.uploadMediaLibraryFile,
  uploadMediaLibraryPath: mediaItemsStore.uploadMediaLibraryPath,
  uploadMediaLibraryUrl: mediaItemsStore.uploadMediaLibraryUrl,
  refreshLibraryIndex: mediaLibraryStore.refreshLibraryIndex,
  refetchItems: mediaItemsStore.refetchItems,
  batchOps: mediaBatchStore,
  ...mediaSelectionState,
};
