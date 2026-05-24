import { loadItemSrc } from "./media-utils";
import type { MediaItem } from "./use-library-items";

const MAX_ACTIVE_THUMBNAIL_LOADS = 6;

type ThumbnailLoadRequest = {
  id: number;
  item: MediaItem;
  signal: AbortSignal;
  controller: AbortController;
  resolve: (src: string) => void;
  reject: (error: unknown) => void;
};

let nextRequestId = 0;
let activeLoads = 0;
const pendingLoads: ThumbnailLoadRequest[] = [];

function abortError() {
  if (typeof DOMException !== "undefined") {
    return new DOMException("thumbnail load aborted", "AbortError");
  }
  return new Error("thumbnail load aborted");
}

function waitForImageLoad(src: string, signal: AbortSignal): Promise<string> {
  if (signal.aborted) {
    return Promise.reject(abortError());
  }
  return new Promise((resolve, reject) => {
    const image = new Image();
    const cleanup = () => {
      signal.removeEventListener("abort", abort);
      image.onload = null;
      image.onerror = null;
    };
    const abort = () => {
      cleanup();
      image.src = "";
      reject(abortError());
    };
    image.onload = () => {
      cleanup();
      resolve(src);
    };
    image.onerror = () => {
      cleanup();
      reject(new Error("thumbnail image load failed"));
    };
    signal.addEventListener("abort", abort, { once: true });
    image.src = src;
  });
}

async function loadScheduledThumbnail(
  item: MediaItem,
  signal: AbortSignal,
): Promise<string> {
  const src = await loadItemSrc(item, signal);
  try {
    return await waitForImageLoad(src, signal);
  } catch (error) {
    if (src.startsWith("blob:")) {
      URL.revokeObjectURL(src);
    }
    throw error;
  }
}

function pumpThumbnailLoads() {
  while (activeLoads < MAX_ACTIVE_THUMBNAIL_LOADS) {
    const request = pendingLoads.pop();
    if (!request) {
      return;
    }
    if (request.signal.aborted) {
      request.reject(abortError());
      continue;
    }
    activeLoads += 1;
    void loadScheduledThumbnail(request.item, request.controller.signal)
      .then(request.resolve, request.reject)
      .finally(() => {
        activeLoads -= 1;
        pumpThumbnailLoads();
      });
  }
}

export function scheduleThumbnailLoad(
  item: MediaItem,
  signal: AbortSignal,
): Promise<string> {
  if (signal.aborted) {
    return Promise.reject(abortError());
  }
  return new Promise((resolve, reject) => {
    const controller = new AbortController();
    const cleanup = () => signal.removeEventListener("abort", abort);
    const finish = (src: string) => {
      cleanup();
      resolve(src);
    };
    const fail = (error: unknown) => {
      cleanup();
      reject(error);
    };
    const request: ThumbnailLoadRequest = {
      id: nextRequestId++,
      item,
      signal,
      controller,
      resolve: finish,
      reject: fail,
    };
    const abort = () => {
      controller.abort();
      const index = pendingLoads.findIndex((pending) => pending.id === request.id);
      if (index !== -1) {
        pendingLoads.splice(index, 1);
        fail(abortError());
      }
    };
    signal.addEventListener("abort", abort, { once: true });
    pendingLoads.push(request);
    pumpThumbnailLoads();
  });
}
