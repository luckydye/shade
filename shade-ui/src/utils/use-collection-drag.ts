import { createRoot, createSignal } from "solid-js";
import * as bridge from "../bridge/index";
import { useCollections } from "./use-collections";

// Minimum pointer travel (px) before a mouse press becomes a drag, so plain
// clicks still select/open tiles instead of starting an OS drag.
const DRAG_THRESHOLD_PX = 6;

type DraggedItem = {
  /** Media locator: a filesystem path or `s3://…`. */
  path: string;
  /** Filename presented to a drop receiver. */
  filename: string;
  /** Collection fingerprint, for dropping onto a sidebar collection. */
  fingerprint: string;
  /** True when the bytes aren't on disk (S3) and must be materialized on drop. */
  remote: boolean;
};

const collectionDragStore = createRoot(() => {
  // True while one of our own tiles is being dragged via the native OS drag.
  const [active, setActive] = createSignal(false);
  const [hoveredCollectionId, setHoveredCollectionId] = createSignal<string | null>(
    null,
  );
  const [draggedCount, setDraggedCount] = createSignal(0);
  let draggedFingerprints: string[] = [];

  // Convert a native drag-drop position (physical px, relative to the webview)
  // into the collection id under the cursor, if any.
  const collectionIdAtPosition = (position?: { x: number; y: number }): string | null => {
    if (!position) {
      return null;
    }
    const ratio = window.devicePixelRatio || 1;
    const element = document.elementFromPoint(position.x / ratio, position.y / ratio);
    const target = element?.closest("[data-collection-drop-id]");
    return target?.getAttribute("data-collection-drop-id") ?? null;
  };

  // Begin a native drag-out for the given tiles. The OS takes over the pointer,
  // so highlighting and the in-app collection drop are driven afterwards by the
  // native drag-drop events (see handleNativeDragEvent), not by pointermove.
  const beginDrag = (items: DraggedItem[], startX: number, startY: number) => {
    if (items.length === 0 || active()) {
      return;
    }
    let started = false;

    const handleMove = (event: PointerEvent) => {
      if (Math.hypot(event.clientX - startX, event.clientY - startY) < DRAG_THRESHOLD_PX) {
        return;
      }
      cleanup();
      started = true;

      if (items.some((item) => item.remote)) {
        // Any remote (S3) item → lazy promised-file drag. Drag-out only; the
        // OS owns the gesture so we don't track collection hover here.
        void bridge
          .startPromiseFileDragOut(
            items.map((item) => ({ path: item.path, filename: item.filename })),
          )
          .catch((error) => {
            console.error("native promised-file drag-out failed", error);
          });
        return;
      }

      // All-local → plugin drag of the real files, with sidebar-collection
      // routing driven by the native drag-drop events.
      draggedFingerprints = items.map((item) => item.fingerprint);
      setDraggedCount(items.length);
      setActive(true);
      // Use the first dragged image as the drag preview icon.
      void bridge
        .startFileDragOut(
          items.map((item) => item.path),
          items[0].path,
        )
        .catch((error) => {
          console.error("native file drag-out failed", error);
        })
        .finally(endDrag);
    };

    const handleUp = () => {
      if (!started) {
        cleanup();
      }
    };

    const cleanup = () => {
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", handleUp);
    };

    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", handleUp);
  };

  const endDrag = () => {
    setActive(false);
    setHoveredCollectionId(null);
    setDraggedCount(0);
    draggedFingerprints = [];
  };

  // Routes a native drag-drop event while one of our tiles is being dragged.
  // Returns true when the event belonged to our drag (caller should not treat
  // it as an external file-upload drop).
  const handleNativeDragEvent = (
    type: NativeDragType,
    position?: { x: number; y: number },
  ): boolean => {
    if (!active()) {
      return false;
    }
    if (type === "leave") {
      setHoveredCollectionId(null);
      return true;
    }
    if (type === "enter" || type === "over") {
      setHoveredCollectionId(collectionIdAtPosition(position));
      return true;
    }
    // drop
    const collectionId = collectionIdAtPosition(position);
    if (collectionId && draggedFingerprints.length > 0) {
      void useCollections().handleAddToCollection(collectionId, draggedFingerprints);
    }
    setHoveredCollectionId(null);
    return true;
  };

  return {
    active,
    hoveredCollectionId,
    count: draggedCount,
    beginDrag,
    handleNativeDragEvent,
  };
});

type NativeDragType = "enter" | "over" | "drop" | "leave";

export function useCollectionDrag() {
  return collectionDragStore;
}
