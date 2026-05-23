import { onCleanup, onMount } from "solid-js";
import {
  MediaNextLibrary,
  MediaPreviousLibrary,
} from "../actions/media-switch-library";
import { MediaToggleSelection } from "../actions/media-toggle-selection";
import { actions } from "./actions";

const MEDIA_ACTION_IDS = [
  "media.toggle-selection",
  "media.prev-library",
  "media.next-library",
];

export function useMediaViewActions() {
  onMount(() => {
    actions.register(MediaToggleSelection);
    actions.register(MediaPreviousLibrary);
    actions.register(MediaNextLibrary);

    onCleanup(() => {
      for (const id of MEDIA_ACTION_IDS) {
        actions.unregister(id);
      }
    });
  });
}
