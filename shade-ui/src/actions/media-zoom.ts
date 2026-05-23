import type { ActionDef } from "../utils/actions";
import { useMediaUi } from "../utils/use-media-ui";

export const MediaZoomIn = {
  id: "media.zoom-in",
  title: "Zoom In",
  group: "Media",
  run: () => {
    useMediaUi().zoomPictureGridIn();
  },
} satisfies ActionDef;

export const MediaZoomOut = {
  id: "media.zoom-out",
  title: "Zoom Out",
  group: "Media",
  run: () => {
    useMediaUi().zoomPictureGridOut();
  },
} satisfies ActionDef;
