import type { ActionDef } from "../utils/actions";
import { useMediaLibrary } from "../utils/use-media-library";

export const MediaPreviousLibrary = {
  id: "media.prev-library",
  title: "Previous Library",
  group: "Media",
  run: () => {
    const mediaLibrary = useMediaLibrary();
    const entries = mediaLibrary.libraryEntries();
    if (entries.length === 0) return;
    const idx = entries.findIndex(
      (lib) => lib.id === mediaLibrary.selectedLibraryId(),
    );
    const nextIdx = idx <= 0 ? entries.length - 1 : idx - 1;
    mediaLibrary.setSelectedLibraryId(entries[nextIdx].id);
  },
} satisfies ActionDef;

export const MediaNextLibrary = {
  id: "media.next-library",
  title: "Next Library",
  group: "Media",
  run: () => {
    const mediaLibrary = useMediaLibrary();
    const entries = mediaLibrary.libraryEntries();
    if (entries.length === 0) return;
    const idx = entries.findIndex(
      (lib) => lib.id === mediaLibrary.selectedLibraryId(),
    );
    const nextIdx = idx === -1 || idx >= entries.length - 1 ? 0 : idx + 1;
    mediaLibrary.setSelectedLibraryId(entries[nextIdx].id);
  },
} satisfies ActionDef;
