import type { ActionDef } from "../utils/actions";
import { state } from "../utils/editor-store";
import { mediaItemKey, openMediaItem } from "../utils/media-utils";
import { useMediaItems } from "../utils/use-media-items";
import { useMediaUi } from "../utils/use-media-ui";

async function switchByOffset(offset: number) {
  const mediaItems = useMediaItems();
  const items = mediaItems.displayedItems();
  if (items.length === 0) return;
  const libraryId = state.activeMediaLibraryId;
  const activeId = state.activeMediaItemId;
  if (!libraryId || !activeId) return;
  const idx = items.findIndex((item) => mediaItemKey(item) === activeId);
  if (idx === -1) return;
  const nextIdx = (idx + offset + items.length) % items.length;
  if (nextIdx === idx) return;
  const next = items[nextIdx];
  try {
    await openMediaItem(next, libraryId, null);
  } catch (err) {
    useMediaUi().setError(err instanceof Error ? err.message : String(err));
  }
}

export const EditorPreviousImage = {
  id: "editor.prev-image",
  title: "Previous Image",
  group: "Editor",
  when: (ctx) => ctx.currentView === "editor",
  run: () => {
    void switchByOffset(-1);
  },
} satisfies ActionDef;

export const EditorNextImage = {
  id: "editor.next-image",
  title: "Next Image",
  group: "Editor",
  when: (ctx) => ctx.currentView === "editor",
  run: () => {
    void switchByOffset(1);
  },
} satisfies ActionDef;
