import type { ActionDef } from "../utils/actions";
import { useMediaSelection } from "../utils/use-media-selection";
import { useMediaUi } from "../utils/use-media-ui";

export function cancelMediaSelection() {
  const mediaSelection = useMediaSelection();
  const mediaUi = useMediaUi();
  mediaSelection.clearMediaSelection();
  mediaUi.setShowApplyPresetMenu(false);
  mediaUi.setShowAddToCollectionMenu(false);
}

export const MediaCancelSelection = {
  id: "media.cancel-selection",
  title: "Cancel Selection",
  group: "Media",
  when: (ctx) => ctx.mediaViewSelectedItemIds.length > 0,
  run: cancelMediaSelection,
} satisfies ActionDef;
