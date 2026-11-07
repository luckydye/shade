import { createResource, createRoot, type InitializedResource } from "solid-js";
import * as bridge from "../bridge/index";
import type { BrowserDirectoryHandle, MediaLibrary } from "../types";

let mediaLibraryListStore: {
  libraries: InitializedResource<MediaLibrary[]>;
  refetch: () => MediaLibrary[] | Promise<MediaLibrary[] | undefined> | null | undefined;
} | null = null;

function getMediaLibraryListStore() {
  if (mediaLibraryListStore) return mediaLibraryListStore;
  mediaLibraryListStore = createRoot(() => {
    const [resource, { refetch }] = createResource(bridge.listMediaLibraries, {
      initialValue: [] as MediaLibrary[],
    });
    return { libraries: resource, refetch };
  });
  return mediaLibraryListStore;
}

export function useMediaLibraryList(): {
  libraries: InitializedResource<MediaLibrary[]>;
  refetch: () => Promise<void>;
  addMediaLibrary: (handle: BrowserDirectoryHandle) => Promise<MediaLibrary>;
  removeMediaLibrary: (id: string) => Promise<void>;
  pickDirectory: () => Promise<BrowserDirectoryHandle | null>;
} {
  const { libraries, refetch } = getMediaLibraryListStore();
  return {
    libraries,
    refetch: async () => {
      await refetch();
    },
    addMediaLibrary: bridge.addMediaLibrary,
    removeMediaLibrary: bridge.removeMediaLibrary,
    pickDirectory: bridge.pickDirectory,
  };
}
