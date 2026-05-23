import type { ActionDef } from "../utils/actions";
import {
  zoomPictureGridIn,
  zoomPictureGridOut,
} from "../utils/picture-grid-state";
import { mediaLibrarySelected } from "./media-helpers";

export const MediaZoomIn = {
  id: "media.zoom-in",
  title: "Zoom In",
  group: "Media",
  when: mediaLibrarySelected,
  run: () => {
    zoomPictureGridIn();
  },
} satisfies ActionDef;

export const MediaZoomOut = {
  id: "media.zoom-out",
  title: "Zoom Out",
  group: "Media",
  when: mediaLibrarySelected,
  run: () => {
    zoomPictureGridOut();
  },
} satisfies ActionDef;
