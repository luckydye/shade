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
};

const collectionDragStore = createRoot(() => {
  // True while one of our own tiles is being dragged via the native OS drag.
  const [active, setActive] = createSignal(false);
  const [hoveredCollectionId, setHoveredCollectionId] = createSignal<string | null>(
    null,
  );
  const [draggedCount, setDraggedCount] = createSignal(0);
  // Live cursor position (CSS px) during a drag, used to render a drag indicator
  // on hosts without a native OS drag image (web). Null when no drag is active.
  const [dragPosition, setDragPosition] = createSignal<{ x: number; y: number } | null>(
    null,
  );

  // Resolve the sidebar collection under a webview-client (CSS) point, if any.
  const collectionIdAtPoint = (x: number, y: number): string | null => {
    const element = document.elementFromPoint(x, y);
    const target = element?.closest("[data-collection-drop-id]");
    return target?.getAttribute("data-collection-drop-id") ?? null;
  };

  const endDrag = () => {
    setHoveredCollectionId(null);
    setDraggedCount(0);
    setDragPosition(null);
    // Keep `active` true briefly after the drop. When the drag is released back
    // onto our own window the OS also fires a native drag-drop event, which the
    // upload handler must ignore (otherwise it tries to re-import the file and
    // errors). The grace window covers that event arriving just after this.
    setTimeout(() => setActive(false), 250);
  };

  // Custom drag of media tiles. We start a native OS drag (so files can land in
  // Finder/other apps); the native source streams cursor positions back to us so
  // we can highlight and drop onto sidebar collections — the webview receives no
  // events while a native drag is in flight.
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
      const fingerprints = items.map((item) => item.fingerprint);
      setDraggedCount(items.length);
      setDragPosition({ x: event.clientX, y: event.clientY });
      setActive(true);

      void bridge
        .startTileDragOut(
          items.map((item) => ({ path: item.path, filename: item.filename })),
          (position) => {
            if (position.phase === "move") {
              setDragPosition({ x: position.x, y: position.y });
              setHoveredCollectionId(collectionIdAtPoint(position.x, position.y));
              return;
            }
            const collectionId = collectionIdAtPoint(position.x, position.y);
            if (position.dropped && collectionId && fingerprints.length > 0) {
              void useCollections().handleAddToCollection(collectionId, fingerprints);
            }
            endDrag();
          },
        )
        .catch((error) => {
          console.error("native tile drag-out failed", error);
          endDrag();
        });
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

  return {
    active,
    hoveredCollectionId,
    count: draggedCount,
    dragPosition,
    beginDrag,
  };
});

export function useCollectionDrag() {
  return collectionDragStore;
}
