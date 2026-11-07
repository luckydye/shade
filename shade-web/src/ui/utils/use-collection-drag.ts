import { createRoot, createSignal } from "solid-js";
import { useCollections } from "./use-collections";

// Minimum pointer travel (px) before a mouse press becomes a drag, so plain
// clicks still select/open tiles instead of starting a drag.
const DRAG_THRESHOLD_PX = 6;

const collectionDragStore = createRoot(() => {
  // True while one of our own tiles is being dragged.
  const [active, setActive] = createSignal(false);
  const [hoveredCollectionId, setHoveredCollectionId] = createSignal<string | null>(null);
  const [draggedCount, setDraggedCount] = createSignal(0);
  // Live cursor position (CSS px) during a drag, used to render the drag
  // indicator. Null when no drag is active.
  const [dragPosition, setDragPosition] = createSignal<{ x: number; y: number } | null>(
    null,
  );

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

  // Resolve the sidebar collection under a client (CSS) point, if any.
  const collectionIdAtPoint = (x: number, y: number): string | null => {
    const element = document.elementFromPoint(x, y);
    const target = element?.closest("[data-collection-drop-id]");
    return target?.getAttribute("data-collection-drop-id") ?? null;
  };

  const endDrag = () => {
    setHoveredCollectionId(null);
    setDraggedCount(0);
    setDragPosition(null);
    setActive(false);
  };

  // Drag of media tiles onto a sidebar collection, tracked with pointer events.
  // `fingerprints` are the collection fingerprints of the dragged items.
  const beginDrag = (fingerprints: string[], startX: number, startY: number) => {
    if (fingerprints.length === 0) {
      return;
    }
    // A fresh press: clear the guard left over from the previous gesture.
    clickGuardArmed = false;
    let started = false;

    // Stop the browser from starting its own native HTML5 drag of the tile
    // image, which would steal our pointer events.
    const preventNativeDrag = (event: DragEvent) => {
      event.preventDefault();
    };

    const cleanup = () => {
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", handleUp);
      window.removeEventListener("pointercancel", handleCancel);
      window.removeEventListener("keydown", handleKeyDown, true);
      window.removeEventListener("dragstart", preventNativeDrag, true);
    };

    // Escape aborts the drag.
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") {
        return;
      }
      event.preventDefault();
      cleanup();
      endDrag();
    };

    const handleMove = (event: PointerEvent) => {
      if (!started) {
        if (
          Math.hypot(event.clientX - startX, event.clientY - startY) < DRAG_THRESHOLD_PX
        ) {
          return;
        }
        started = true;
        setDraggedCount(fingerprints.length);
        setActive(true);
      }
      setDragPosition({ x: event.clientX, y: event.clientY });
      setHoveredCollectionId(collectionIdAtPoint(event.clientX, event.clientY));
    };

    const handleUp = (event: PointerEvent) => {
      cleanup();
      if (!started) {
        return;
      }
      const collectionId = collectionIdAtPoint(event.clientX, event.clientY);
      if (collectionId) {
        void useCollections().handleAddToCollection(collectionId, fingerprints);
      }
      endDrag();
      // Ignore the click the browser fires next on the tile we dragged from.
      clickGuardArmed = true;
    };

    const handleCancel = () => {
      cleanup();
      if (started) {
        endDrag();
      }
    };

    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", handleUp);
    window.addEventListener("pointercancel", handleCancel);
    window.addEventListener("keydown", handleKeyDown, true);
    window.addEventListener("dragstart", preventNativeDrag, true);
  };

  return {
    active,
    consumeClickGuard,
    hoveredCollectionId,
    count: draggedCount,
    dragPosition,
    beginDrag,
  };
});

export function useCollectionDrag() {
  return collectionDragStore;
}
