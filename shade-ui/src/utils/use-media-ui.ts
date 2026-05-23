import { createRoot, createSignal, type Setter } from "solid-js";

const PICTURE_GRID_MAX_ZOOM_INDEX = 6;

export type MediaUiStore = {
  isSubmitting: () => boolean;
  setIsSubmitting: Setter<boolean>;
  showApplyPresetMenu: () => boolean;
  setShowApplyPresetMenu: Setter<boolean>;
  error: () => string | null;
  setError: Setter<string | null>;
  mediaActionStatus: () => string | null;
  setMediaActionStatus: Setter<string | null>;
  pictureGridZoomIndex: () => number;
  setPictureGridZoomIndex: Setter<number>;
  canZoomPictureGridIn: () => boolean;
  canZoomPictureGridOut: () => boolean;
  zoomPictureGridIn: () => void;
  zoomPictureGridOut: () => void;
  collectionsMobileSidebarOpen: () => boolean;
  setCollectionsMobileSidebarOpen: Setter<boolean>;
  showAddToCollectionMenu: () => boolean;
  setShowAddToCollectionMenu: Setter<boolean>;
};

const mediaUiStore = createRoot(() => {
  const [isSubmitting, setIsSubmitting] = createSignal(false);
  const [showApplyPresetMenu, setShowApplyPresetMenu] = createSignal(false);
  const [mediaActionStatus, setMediaActionStatus] = createSignal<string | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [pictureGridZoomIndex, setPictureGridZoomIndex] = createSignal(3);
  const [collectionsMobileSidebarOpen, setCollectionsMobileSidebarOpen] =
    createSignal(false);
  const [showAddToCollectionMenu, setShowAddToCollectionMenu] = createSignal(false);

  return {
    isSubmitting,
    setIsSubmitting,
    showApplyPresetMenu,
    setShowApplyPresetMenu,
    error,
    setError,
    mediaActionStatus,
    setMediaActionStatus,
    pictureGridZoomIndex,
    setPictureGridZoomIndex,
    canZoomPictureGridIn: () => pictureGridZoomIndex() < PICTURE_GRID_MAX_ZOOM_INDEX,
    canZoomPictureGridOut: () => pictureGridZoomIndex() > 0,
    zoomPictureGridIn: () =>
      setPictureGridZoomIndex((index) =>
        Math.min(PICTURE_GRID_MAX_ZOOM_INDEX, index + 1),
      ),
    zoomPictureGridOut: () =>
      setPictureGridZoomIndex((index) => Math.max(0, index - 1)),
    collectionsMobileSidebarOpen,
    setCollectionsMobileSidebarOpen,
    showAddToCollectionMenu,
    setShowAddToCollectionMenu,
  } satisfies MediaUiStore;
});

export function useMediaUi() {
  return mediaUiStore;
}
