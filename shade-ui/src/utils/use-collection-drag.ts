import { createRoot, createSignal } from "solid-js";
import * as bridge from "../bridge/index";
import { isTauriRuntime } from "../utils";
import { isS3Library, libraryIsWritable } from "./media-utils";
import { useCollections } from "./use-collections";
import { useMediaLibrary } from "./use-media-library";
import { useMediaUi } from "./use-media-ui";

// Minimum pointer travel (px) before a mouse press becomes a drag, so plain
// clicks still select/open tiles instead of starting a drag.
const DRAG_THRESHOLD_PX = 6;

type DraggedItem = {
  /** Media locator: a filesystem path or `s3://…`. */
  path: string;
  /** Filename presented to a drop receiver. */
  filename: string;
  /** Collection fingerprint, for dropping onto a sidebar collection. */
  fingerprint: string;
};

const collectionDragStore = createRoot(() => {
  // True while one of our own tiles is being dragged via the native OS drag.
  const [active, setActive] = createSignal(false);
  const [hoveredCollectionId, setHoveredCollectionId] = createSignal<string | null>(null);
  // The library tab under the cursor, if it's a valid copy target.
  const [hoveredLibraryId, setHoveredLibraryId] = createSignal<string | null>(null);
  const [draggedCount, setDraggedCount] = createSignal(0);
  // Live cursor position (CSS px) during a drag, used to render a drag indicator
  // on hosts without a native OS drag image (web). Null when no drag is active.
  const [dragPosition, setDragPosition] = createSignal<{ x: number; y: number } | null>(
    null,
  );
  // Paths handed to the OS drag on the last drag-out. When that drag is released
  // back onto our own window the OS fires a file-drop event; the upload handler
  // matches it against these paths to recognize it as our own drag and ignore it
  // — an order-independent content match, no time window. Reset when the next
  // press starts (so a later, genuine re-import of the same file isn't blocked).
  let lastDragOutPaths: string[] = [];
  const isOwnDragOutDrop = (paths: string[]) =>
    paths.length > 0 && paths.every((path) => lastDragOutPaths.includes(path));

  // Armed on the pointerup that ends a real drag, so the synthetic click the
  // browser fires next on the source tile is ignored by the tile's click handler
  // (a pointer drag, unlike an HTML5 drag, still produces a click). Consumed
  // once; reset when the next press starts.
  let clickGuardArmed = false;
  const consumeClickGuard = () => {
    const armed = clickGuardArmed;
    clickGuardArmed = false;
    return armed;
  };

  // Resolve the sidebar collection under a webview-client (CSS) point, if any.
  const collectionIdAtPoint = (x: number, y: number): string | null => {
    const element = document.elementFromPoint(x, y);
    const target = element?.closest("[data-collection-drop-id]");
    return target?.getAttribute("data-collection-drop-id") ?? null;
  };

  // Resolve the library tab under a point, if it's a valid copy target. Only
  // writable, non-current libraries are tagged with `data-library-drop-id`.
  const libraryIdAtPoint = (x: number, y: number): string | null => {
    const element = document.elementFromPoint(x, y);
    const target = element?.closest("[data-library-drop-id]");
    return target?.getAttribute("data-library-drop-id") ?? null;
  };

  // Copy the dragged items (by source path) into another library.
  const copyItemsToLibrary = async (libraryId: string, items: DraggedItem[]) => {
    const mediaLibrary = useMediaLibrary();
    const mediaUi = useMediaUi();
    const target = mediaLibrary.libraryEntries().find((lib) => lib.id === libraryId);
    if (!target || !libraryIsWritable(target) || items.length === 0) {
      return;
    }
    if (mediaUi.isSubmitting()) {
      mediaUi.setError("media library operation already in progress");
      return;
    }
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    try {
      for (const item of items) {
        // Copies by reading the source bytes (so S3-backed items, which have no
        // local file, work too) rather than uploading a filesystem path.
        await bridge.copyMediaToLibrary(libraryId, item.path, item.filename);
      }
      if (isS3Library(target)) {
        await mediaLibrary.refreshLibraryIndex(libraryId);
      }
    } catch (error) {
      mediaUi.setError(error instanceof Error ? error.message : String(error));
    } finally {
      mediaUi.setIsSubmitting(false);
    }
  };

  const endDrag = () => {
    setHoveredCollectionId(null);
    setHoveredLibraryId(null);
    setDraggedCount(0);
    setDragPosition(null);
    setActive(false);
  };

  // Drag of media tiles. In-app (dropping onto a sidebar collection or
  // cancelling) is tracked entirely with pointer events here — we never start
  // an OS drag for that, because a completed NSDraggingSession leaves the
  // webview unable to receive the next pointerdown (the OS absorbs the first
  // click after a drag), which silently breaks the *next* drag. The OS drag is
  // started only when the pointer leaves the window, so files can still be
  // dropped into Finder / other apps.
  const beginDrag = (items: DraggedItem[], startX: number, startY: number) => {
    if (items.length === 0) {
      return;
    }
    // A fresh press: clear guards left over from the previous gesture.
    lastDragOutPaths = [];
    clickGuardArmed = false;
    const fingerprints = items.map((item) => item.fingerprint);
    let started = false;
    let handedOff = false;

    // Stop the webview from starting its own native HTML5 drag of the tile
    // image, which would steal our pointer events. `dragstart` only fires for
    // drags originating in-document, so OS file-drops for upload are unaffected.
    const preventNativeDrag = (event: DragEvent) => {
      event.preventDefault();
    };

    const cleanup = () => {
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", handleUp);
      window.removeEventListener("pointercancel", handleCancel);
      window.removeEventListener("pointerout", handleWindowExit);
      window.removeEventListener("keydown", handleKeyDown, true);
      window.removeEventListener("dragstart", preventNativeDrag, true);
    };

    // Escape aborts the in-app drag (the pointer path has no native ESC handling).
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") {
        return;
      }
      event.preventDefault();
      cleanup();
      endDrag();
    };

    const finishDrop = (x: number, y: number, dropped: boolean) => {
      if (!dropped) {
        endDrag();
        return;
      }
      // Dropping onto another library copies the files there; otherwise a drop
      // onto a sidebar collection adds them to it.
      const libraryId = libraryIdAtPoint(x, y);
      if (libraryId) {
        void copyItemsToLibrary(libraryId, items);
      } else {
        const collectionId = collectionIdAtPoint(x, y);
        if (collectionId && fingerprints.length > 0) {
          void useCollections().handleAddToCollection(collectionId, fingerprints);
        }
      }
      endDrag();
    };

    // Pointer left the window → hand the gesture to the OS drag so the files can
    // land in Finder / another app. Once the OS drag runs the webview is frozen,
    // but that only affects this rarer drag-out path.
    const handoffToOsDrag = () => {
      handedOff = true;
      cleanup();
      // Remember what we handed to the OS so a release back onto our own window
      // is recognized as our own drag (see `isOwnDragOutDrop`).
      lastDragOutPaths = items.map((item) => item.path);
      void bridge
        .startTileDragOut(
          items.map((item) => ({ path: item.path, filename: item.filename })),
          (position) => {
            if (position.phase === "move") {
              setDragPosition({ x: position.x, y: position.y });
              setHoveredCollectionId(collectionIdAtPoint(position.x, position.y));
              return;
            }
            finishDrop(position.x, position.y, position.dropped);
          },
        )
        .catch((error) => {
          console.error("native tile drag-out failed", error);
          endDrag();
        });
    };

    // A small margin so we trigger on the last in-window move event (the webview
    // may not deliver a move once the pointer is actually past the edge).
    const EDGE_MARGIN = 2;
    const pointerLeftWindow = (x: number, y: number) =>
      x <= EDGE_MARGIN ||
      y <= EDGE_MARGIN ||
      x >= window.innerWidth - EDGE_MARGIN ||
      y >= window.innerHeight - EDGE_MARGIN;

    // Fires when the pointer actually exits the window (relatedTarget is null),
    // the reliable signal for a drag-out even when no edge move event lands.
    const handleWindowExit = (event: PointerEvent) => {
      if (started && !handedOff && isTauriRuntime() && event.relatedTarget === null) {
        handoffToOsDrag();
      }
    };

    const handleMove = (event: PointerEvent) => {
      if (!started) {
        if (
          Math.hypot(event.clientX - startX, event.clientY - startY) < DRAG_THRESHOLD_PX
        ) {
          return;
        }
        started = true;
        setDraggedCount(items.length);
        setActive(true);
      }
      // Hand off to the OS drag (Finder/export) only once the pointer leaves the
      // window. In the browser there is no OS drag to hand off to.
      if (isTauriRuntime() && pointerLeftWindow(event.clientX, event.clientY)) {
        handoffToOsDrag();
        return;
      }
      setDragPosition({ x: event.clientX, y: event.clientY });
      // A library tab takes precedence over a collection as the drop target.
      const libraryId = libraryIdAtPoint(event.clientX, event.clientY);
      setHoveredLibraryId(libraryId);
      setHoveredCollectionId(
        libraryId ? null : collectionIdAtPoint(event.clientX, event.clientY),
      );
    };

    const handleUp = (event: PointerEvent) => {
      if (handedOff) {
        return;
      }
      cleanup();
      if (!started) {
        return;
      }
      finishDrop(event.clientX, event.clientY, true);
      // Ignore the click the browser fires next on the tile we dragged from.
      clickGuardArmed = true;
    };

    const handleCancel = (event: PointerEvent) => {
      if (handedOff) {
        return;
      }
      cleanup();
      if (!started) {
        return;
      }
      finishDrop(event.clientX, event.clientY, false);
    };

    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", handleUp);
    window.addEventListener("pointercancel", handleCancel);
    window.addEventListener("pointerout", handleWindowExit);
    window.addEventListener("keydown", handleKeyDown, true);
    window.addEventListener("dragstart", preventNativeDrag, true);
  };

  return {
    active,
    isOwnDragOutDrop,
    consumeClickGuard,
    hoveredCollectionId,
    hoveredLibraryId,
    count: draggedCount,
    dragPosition,
    beginDrag,
  };
});

export function useCollectionDrag() {
  return collectionDragStore;
}
