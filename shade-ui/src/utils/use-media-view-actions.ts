import { onCleanup, onMount } from "solid-js";
import {
  MediaNavigateDown,
  MediaNavigateLeft,
  MediaNavigateRight,
  MediaNavigateUp,
} from "../actions/media-navigate";
import { MediaSelectAll } from "../actions/media-select-all";
import {
  MediaNextLibrary,
  MediaPreviousLibrary,
} from "../actions/media-switch-library";
import { MediaToggleSelection } from "../actions/media-toggle-selection";
import { MediaZoomIn, MediaZoomOut } from "../actions/media-zoom";
import { actions } from "./actions";
import { useMediaViewStore } from "./media-view-store";

const MEDIA_ACTION_IDS = [
  "media.select-all",
  "media.toggle-selection",
  "media.navigate-up",
  "media.navigate-down",
  "media.navigate-left",
  "media.navigate-right",
  "media.prev-library",
  "media.next-library",
  "media.zoom-in",
  "media.zoom-out",
];

export function useMediaViewActions() {
  const store = useMediaViewStore();

  onMount(() => {
    actions.register(MediaSelectAll);
    actions.register(MediaToggleSelection);
    actions.register(MediaNavigateUp);
    actions.register(MediaNavigateDown);
    actions.register(MediaNavigateLeft);
    actions.register(MediaNavigateRight);
    actions.register(MediaPreviousLibrary);
    actions.register(MediaNextLibrary);
    actions.register(MediaZoomIn);
    actions.register(MediaZoomOut);

    const handlePointerDown = () => {
      store.setKeyboardNavActive(false);
    };
    document.addEventListener("pointerdown", handlePointerDown);
    onCleanup(() => {
      document.removeEventListener("pointerdown", handlePointerDown);
      for (const id of MEDIA_ACTION_IDS) {
        actions.unregister(id);
      }
    });
  });
}
