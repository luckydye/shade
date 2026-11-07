import { createEffect, createMemo, createRoot, createSignal } from "solid-js";
import type { LibraryEntry } from "./media-utils";
import { useMediaLibraryList } from "./use-media-library-list";

const mediaLibraryStore = createRoot(() => {
  const { libraries, refetch: refetchLibraries } = useMediaLibraryList();
  const [selectedLibraryId, setSelectedLibraryId] = createSignal<string | null>(null);

  const libraryEntries = createMemo<LibraryEntry[]>(() => libraries() ?? []);
  const selectedLibrary = createMemo(
    () => libraryEntries().find((library) => library.id === selectedLibraryId()) ?? null,
  );
  const hasLibraries = createMemo(() => libraryEntries().length > 0);

  createEffect(() => {
    const availableLibraries = libraryEntries();
    const current = selectedLibraryId();
    if (current && availableLibraries.some((library) => library.id === current)) {
      return;
    }
    setSelectedLibraryId(availableLibraries[0]?.id ?? null);
  });

  return {
    selectedLibraryId,
    setSelectedLibraryId,
    selectedLibrary,
    libraryEntries,
    refetchLibraries,
    hasLibraries,
  };
});

export function useMediaLibrary() {
  return mediaLibraryStore;
}
