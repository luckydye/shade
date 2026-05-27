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
  zoomPictureGridBy: (delta: number) => void;
  collectionsMobileSidebarOpen: () => boolean;
  setCollectionsMobileSidebarOpen: Setter<boolean>;
  showAddToCollectionMenu: () => boolean;
  setShowAddToCollectionMenu: Setter<boolean>;
};

const clampPictureGridZoomIndex = (index: number) =>
  Math.max(0, Math.min(PICTURE_GRID_MAX_ZOOM_INDEX, index));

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
      setPictureGridZoomIndex((index) => clampPictureGridZoomIndex(index + 1)),
    zoomPictureGridOut: () =>
      setPictureGridZoomIndex((index) => clampPictureGridZoomIndex(index - 1)),
    zoomPictureGridBy: (delta) =>
      setPictureGridZoomIndex((index) => {
        const nextIndex = clampPictureGridZoomIndex(index + delta);
        console.log("[picture-grid-zoom-delta]", {
          delta,
          fromIndex: index,
          toIndex: nextIndex,
          appliedDelta: nextIndex - index,
        });
        return nextIndex;
      }),
    collectionsMobileSidebarOpen,
    setCollectionsMobileSidebarOpen,
    showAddToCollectionMenu,
    setShowAddToCollectionMenu,
  } satisfies MediaUiStore;
});

export function useMediaUi() {
  return mediaUiStore;
}
