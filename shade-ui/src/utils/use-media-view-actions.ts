import { onCleanup, onMount } from "solid-js";
import {
  MediaNextLibrary,
  MediaPreviousLibrary,
} from "../actions/media-switch-library";
import { MediaSelectAll } from "../actions/media-select-all";
import { MediaToggleSelection } from "../actions/media-toggle-selection";
import { MediaZoomIn, MediaZoomOut } from "../actions/media-zoom";
import { actions } from "./actions";

const MEDIA_ACTION_IDS = [
  "media.select-all",
  "media.toggle-selection",
  "media.prev-library",
  "media.next-library",
  "media.zoom-in",
  "media.zoom-out",
];

export function useMediaViewActions() {
  onMount(() => {
    actions.register(MediaSelectAll);
    actions.register(MediaToggleSelection);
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
}
