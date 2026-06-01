import type {
  BrowserPresetLayer,
  DragPositionEvent,
  HostHooks,
  NativeDragDropPayload,
  PreviewFrame,
  PreviewRequest,
} from "shade-ui/src/types";
import { browserSnapshotsPlatform } from "shade-wasm/worker/snapshots";
import { applyBrowserPresetLayer } from "./browser-preset-apply";
import { browserLibraryCache } from "./library-cache";
import { browserMediaPlatform } from "./media";
import { getSharedWorker } from "./worker-transport";

// ── Legacy workerCall infrastructure ─────────────────────────────────────────
// Pre-unified-protocol JS↔worker request/response messaging. The Tauri side
// has nothing equivalent — these power the lifecycle ops (open, render, etc.)
// on the web until they migrate to the unified MutationRequest protocol.

let nextWorkerRequestId = 1;
let workerReadyResolve: (() => void) | null = null;
const workerReadyPromise = new Promise<void>((res) => {
  workerReadyResolve = res;
});
interface PendingRequest {
  responseType: string;
  resolve: (value: unknown) => void;
  reject: (reason: unknown) => void;
}
const pendingRequests = new Map<number, PendingRequest>();
let legacyHandlerInstalled = false;

function ensureLegacyHandler() {
  if (legacyHandlerInstalled) return;
  legacyHandlerInstalled = true;
  const worker = getSharedWorker();
  worker.onmessage = (e: MessageEvent) => {
    const msg = e.data;
    if (msg?.type === "ready") {
      workerReadyResolve?.();
      return;
    }
    const requestId =
      typeof msg?.requestId === "number" ? (msg.requestId as number) : null;
    if (requestId === null) return;
    const pending = pendingRequests.get(requestId);
    if (!pending) return;
    pendingRequests.delete(requestId);
    if (msg.type === "error") {
      pending.reject(new Error(String(msg.message ?? "worker request failed")));
      return;
    }
    if (msg.type !== pending.responseType) {
      pending.reject(
        new Error(
          `unexpected worker response: expected ${pending.responseType}, got ${msg.type}`,
        ),
      );
      return;
    }
    pending.resolve(msg);
  };
  worker.postMessage({ type: "init" });
}

function workerCall<T>(
  message: Record<string, unknown>,
  responseType: string,
  transfer: Transferable[] = [],
): Promise<T> {
  ensureLegacyHandler();
  return new Promise((resolve, reject) => {
    const requestId = nextWorkerRequestId++;
    pendingRequests.set(requestId, {
      responseType,
      resolve: resolve as (v: unknown) => void,
      reject,
    });
    getSharedWorker().postMessage({ ...message, requestId }, transfer);
  });
}

async function ensureWorkerReady() {
  ensureLegacyHandler();
  await workerReadyPromise;
}

// ── DOM helpers used by exportImage ──────────────────────────────────────────

function previewFrameToImageData(frame: PreviewFrame): ImageData {
  if (frame.kind === "rgba-float16") {
    return new ImageData(frame.pixels as never, frame.width, frame.height, {
      pixelFormat: "rgba-float16",
      colorSpace: frame.colorSpace,
    } as ImageDataSettings);
  }
  return new ImageData(
    new Uint8ClampedArray(
      frame.pixels.buffer as ArrayBuffer,
      frame.pixels.byteOffset,
      frame.pixels.byteLength,
    ),
    frame.width,
    frame.height,
  );
}

async function imageDataToBlob(image: ImageData) {
  const canvas = document.createElement("canvas");
  canvas.width = image.width;
  canvas.height = image.height;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("2d canvas context is unavailable");
  context.putImageData(image, 0, 0);
  const blob = await new Promise<Blob | null>((resolve) => {
    canvas.toBlob(resolve, "image/png");
  });
  if (!blob) throw new Error("failed to encode preview as png");
  return blob;
}

function downloadBlob(blob: Blob, fileName: string) {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = fileName;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}

async function loadEncodedBytes(bytes: ArrayBuffer, fileName?: string) {
  await ensureWorkerReady();
  const result = await workerCall<{
    layerCount: number;
    canvasWidth: number;
    canvasHeight: number;
    source_bit_depth: string;
    fingerprint: string;
  }>({ type: "load_image_encoded", bytes, fileName }, "image_loaded", [bytes]);
  return {
    layer_count: result.layerCount,
    canvas_width: result.canvasWidth,
    canvas_height: result.canvasHeight,
    source_bit_depth: result.source_bit_depth,
    fingerprint: result.fingerprint,
  };
}

function clonePreviewRequest(request?: PreviewRequest): PreviewRequest | undefined {
  if (!request) return undefined;
  return {
    target_width: request.target_width,
    target_height: request.target_height,
    ...(request.crop
      ? {
          crop: {
            x: request.crop.x,
            y: request.crop.y,
            width: request.crop.width,
            height: request.crop.height,
          },
        }
      : {}),
    ...(request.ignore_frame !== undefined ? { ignore_frame: request.ignore_frame } : {}),
  };
}

export const webHostHooks: HostHooks = {
  ...browserLibraryCache,

  async pickDirectory() {
    return browserMediaPlatform.pickDirectory();
  },
  listMediaLibraries: browserMediaPlatform.listMediaLibraries,
  listLibraryImages: browserMediaPlatform.listLibraryImages,
  addMediaLibrary: browserMediaPlatform.addMediaLibrary,
  removeMediaLibrary: browserMediaPlatform.removeMediaLibrary,
  async pickExportTarget() {
    const win = window as unknown as {
      showSaveFilePicker?: (opts: Record<string, unknown>) => Promise<{ name: string }>;
    };
    if (!win.showSaveFilePicker) {
      throw new Error("save dialog is unavailable in this browser");
    }
    const handle = await win.showSaveFilePicker({
      types: [
        { description: "PNG Image", accept: { "image/png": [".png"] } },
        { description: "JPEG Image", accept: { "image/jpeg": [".jpg", ".jpeg"] } },
      ],
    });
    return handle.name;
  },
  async listenNativeDragDrop(listener) {
    const drag = (type: NativeDragDropPayload["type"]) => (event: DragEvent) => {
      event.preventDefault();
      const paths: string[] = [];
      if (event.dataTransfer) {
        for (const item of Array.from(event.dataTransfer.files)) {
          paths.push(item.name);
        }
      }
      listener({ type, paths });
    };
    const onEnter = drag("enter");
    const onOver = drag("over");
    const onDrop = drag("drop");
    const onLeave = drag("leave");
    window.addEventListener("dragenter", onEnter);
    window.addEventListener("dragover", onOver);
    window.addEventListener("drop", onDrop);
    window.addEventListener("dragleave", onLeave);
    return () => {
      window.removeEventListener("dragenter", onEnter);
      window.removeEventListener("dragover", onOver);
      window.removeEventListener("drop", onDrop);
      window.removeEventListener("dragleave", onLeave);
    };
  },
  async startTileDragOut(items, onPosition) {
    // Web fallback for native OS drag-out. Browsers can't push files to Finder
    // or stream cursor positions from an OS drag, so we drive the same
    // DragPositionEvent contract from pointer events instead. This only supports
    // dropping onto in-app sidebar collections (the meaningful web target) — the
    // caller (use-collection-drag) resolves the collection under (x, y) itself.
    void items;
    await new Promise<void>((resolve) => {
      let settled = false;

      const emit = (x: number, y: number, phase: DragPositionEvent["phase"]) => {
        onPosition({ phase, x, y, dropped: phase === "end" });
      };

      const onMove = (event: PointerEvent) => {
        emit(event.clientX, event.clientY, "move");
      };

      const finish = (event: PointerEvent) => {
        if (settled) return;
        settled = true;
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", finish);
        window.removeEventListener("pointercancel", onCancel);
        emit(event.clientX, event.clientY, "end");
        resolve();
      };

      const onCancel = (event: PointerEvent) => {
        // A cancelled drag drops nowhere: report the end without a drop.
        if (settled) return;
        settled = true;
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", finish);
        window.removeEventListener("pointercancel", onCancel);
        onPosition({ phase: "end", x: event.clientX, y: event.clientY, dropped: false });
        resolve();
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", finish);
      window.addEventListener("pointercancel", onCancel);
    });
  },

  // ── Image lifecycle ─────────────────────────────────────────────────
  async openImage(path) {
    const source = await browserMediaPlatform.getImageSource(path);
    const info = await loadEncodedBytes(source.bytes, source.fileName ?? path);
    await browserMediaPlatform.registerImageFingerprint(path, info.fingerprint);
    return info;
  },
  async openImageFile(file) {
    const source = await browserMediaPlatform.getImageFileSource(file, file.name);
    return loadEncodedBytes(source.bytes, source.fileName ?? file.name);
  },
  async openPeerImage() {
    throw new Error("peer image loading requires the Tauri runtime");
  },
  async prepareImageOpen(path) {
    return browserMediaPlatform.prepareImageOpen(path);
  },
  async exportImage(path) {
    const stack = await this.getLayerStack();
    // The export output region is the document frame (crop / expanded canvas).
    const frameRect = (
      stack as typeof stack & {
        frame?: { x: number; y: number; width: number; height: number } | null;
      }
    ).frame ?? {
      x: 0,
      y: 0,
      width: stack.canvas_width,
      height: stack.canvas_height,
    };
    const frame = await this.renderPreview({
      target_width: Math.max(1, Math.round(frameRect.width)),
      target_height: Math.max(1, Math.round(frameRect.height)),
      crop: {
        x: frameRect.x,
        y: frameRect.y,
        width: frameRect.width,
        height: frameRect.height,
      },
    });
    const blob = await imageDataToBlob(previewFrameToImageData(frame));
    downloadBlob(blob, path || "shade-export.png");
  },
  async renderPreview(request?: PreviewRequest) {
    await ensureWorkerReady();
    const safeRequest = clonePreviewRequest(request);
    const result = await workerCall<{
      pixels: Uint8Array;
      width: number;
      height: number;
    }>({ type: "render_preview", request: safeRequest }, "preview_rendered");
    if (!(result.pixels instanceof Uint8Array)) {
      throw new Error("preview worker returned pixels in an unexpected format");
    }
    return {
      kind: "rgba",
      pixels: result.pixels,
      width: result.width,
      height: result.height,
    };
  },
  async getLayerStack() {
    await ensureWorkerReady();
    const result = await workerCall<{ data: string }>({ type: "get_stack" }, "stack");
    return JSON.parse(result.data);
  },
  async getMaskThumbnail() {
    throw new Error("getMaskThumbnail is only implemented for Tauri");
  },
  async restoreCurrentBrowserSnapshot(fingerprint) {
    const snapshot = await browserSnapshotsPlatform.getCurrentSnapshot(fingerprint);
    if (!snapshot) return false;
    if ("file" in snapshot) {
      const { replaceStack } = await import("shade-ui/src/bridge/index");
      await replaceStack(JSON.stringify(snapshot.file));
      return true;
    }
    for (const layer of snapshot.layers as BrowserPresetLayer[]) {
      await applyBrowserPresetLayer(layer);
    }
    return true;
  },
};
