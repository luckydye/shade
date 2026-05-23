import type { ActionDef } from "../utils/actions";
import { mediaUiStore } from "../utils/media-ui-store";

export const MediaZoomIn = {
  id: "media.zoom-in",
  title: "Zoom In",
  group: "Media",
  run: () => {
    mediaUiStore.zoomPictureGridIn();
  },
} satisfies ActionDef;

export const MediaZoomOut = {
  id: "media.zoom-out",
  title: "Zoom Out",
  group: "Media",
  run: () => {
    mediaUiStore.zoomPictureGridOut();
  },
} satisfies ActionDef;
