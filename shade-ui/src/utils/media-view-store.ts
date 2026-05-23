import { mediaViewStore, type MediaViewStore } from "./media-stores";

export type { MediaViewStore };

export function useMediaViewStore(): MediaViewStore {
  return mediaViewStore;
}
