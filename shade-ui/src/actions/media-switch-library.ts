import type { ActionDef } from "../utils/actions";
import { mediaLibraryStore } from "../utils/media-library-store";

export const MediaPreviousLibrary = {
  id: "media.prev-library",
  title: "Previous Library",
  group: "Media",
  run: () => {
    const entries = mediaLibraryStore.libraryEntries();
    if (entries.length === 0) return;
    const idx = entries.findIndex(
      (lib) => lib.id === mediaLibraryStore.selectedLibraryId(),
    );
    const nextIdx = idx <= 0 ? entries.length - 1 : idx - 1;
    mediaLibraryStore.setSelectedLibraryId(entries[nextIdx].id);
  },
} satisfies ActionDef;

export const MediaNextLibrary = {
  id: "media.next-library",
  title: "Next Library",
  group: "Media",
  run: () => {
    const entries = mediaLibraryStore.libraryEntries();
    if (entries.length === 0) return;
    const idx = entries.findIndex(
      (lib) => lib.id === mediaLibraryStore.selectedLibraryId(),
    );
    const nextIdx = idx === -1 || idx >= entries.length - 1 ? 0 : idx + 1;
    mediaLibraryStore.setSelectedLibraryId(entries[nextIdx].id);
  },
} satisfies ActionDef;
