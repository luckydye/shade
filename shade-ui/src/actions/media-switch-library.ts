import type { ActionDef } from "../utils/actions";
import { useMediaViewStore } from "../utils/media-view-store";
import { mediaLibrarySelected } from "./media-helpers";

export const MediaPreviousLibrary = {
  id: "media.prev-library",
  title: "Previous Library",
  group: "Media",
  when: mediaLibrarySelected,
  run: () => {
    const store = useMediaViewStore();
    const entries = store.libraryEntries();
    if (entries.length === 0) return;
    const idx = entries.findIndex((lib) => lib.id === store.selectedLibraryId());
    const nextIdx = idx <= 0 ? entries.length - 1 : idx - 1;
    store.setSelectedLibraryId(entries[nextIdx].id);
  },
} satisfies ActionDef;

export const MediaNextLibrary = {
  id: "media.next-library",
  title: "Next Library",
  group: "Media",
  when: mediaLibrarySelected,
  run: () => {
    const store = useMediaViewStore();
    const entries = store.libraryEntries();
    if (entries.length === 0) return;
    const idx = entries.findIndex((lib) => lib.id === store.selectedLibraryId());
    const nextIdx = idx === -1 || idx >= entries.length - 1 ? 0 : idx + 1;
    store.setSelectedLibraryId(entries[nextIdx].id);
  },
} satisfies ActionDef;
