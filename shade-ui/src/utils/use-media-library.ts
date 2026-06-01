import { createEffect, createMemo, createRoot, createSignal } from "solid-js";
import {
  isLibraryOffline,
  isLocalLibraryRefreshing,
  isPeerLibrary,
  type LibraryEntry,
  libraryIsWritable,
} from "./media-utils";
import { useMediaLibraryList } from "./use-media-library-list";
import { usePeerDiscovery } from "./use-peer-discovery";

const mediaLibraryStore = createRoot(() => {
  const {
    libraries,
    refetch: refetchLibraries,
    refreshLibraryIndex,
  } = useMediaLibraryList();
  const [selectedLibraryId, setSelectedLibraryId] = createSignal<string | null>(null);
  const { peers: discoveredPeers } = usePeerDiscovery();
  const onlinePeerIds = createMemo(
    () => new Set(discoveredPeers().map((peer) => peer.endpoint_id)),
  );

  const libraryEntries = createMemo<LibraryEntry[]>(() => libraries() ?? []);
  const selectedLibrary = createMemo(
    () => libraryEntries().find((library) => library.id === selectedLibraryId()) ?? null,
  );
  const selectedLibraryIsRefreshing = createMemo(
    () => isLocalLibraryRefreshing(selectedLibrary()) === true,
  );
  const selectedLibraryIsOffline = createMemo(() =>
    isLibraryOffline(selectedLibrary(), onlinePeerIds()),
  );
  const hasLibraries = createMemo(() => libraryEntries().length > 0);
  const canWriteSelectedLibrary = createMemo(() => libraryIsWritable(selectedLibrary()));

  createEffect(() => {
    const availableLibraries = libraryEntries();
    if (!availableLibraries.length) {
      setSelectedLibraryId(null);
      return;
    }
    const current = selectedLibraryId();
    if (current && availableLibraries.some((library) => library.id === current)) {
      return;
    }
    const firstLocalLibrary = availableLibraries.find(
      (library) => !isPeerLibrary(library),
    );
    setSelectedLibraryId(firstLocalLibrary?.id ?? null);
  });

  return {
    selectedLibraryId,
    setSelectedLibraryId,
    selectedLibrary,
    libraryEntries,
    refetchLibraries,
    refreshLibraryIndex,
    hasLibraries,
    selectedLibraryIsRefreshing,
    selectedLibraryIsOffline,
    canWriteSelectedLibrary,
  };
});

export function useMediaLibrary() {
  return mediaLibraryStore;
}
