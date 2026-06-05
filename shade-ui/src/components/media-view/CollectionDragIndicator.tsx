import type { Component } from "solid-js";
import { Show } from "solid-js";
import { Portal } from "solid-js/web";
import { useCollectionDrag } from "../../utils/use-collection-drag";

// Cursor-following badge shown while dragging media tiles onto collections.
// In-app drags are pointer-based on every platform (the OS drag only kicks in
// once the pointer leaves the window for a Finder/export handoff), so the
// webview can render this for the whole in-app phase.
export const CollectionDragIndicator: Component = () => {
  const collectionDrag = useCollectionDrag();
  const position = () => (collectionDrag.active() ? collectionDrag.dragPosition() : null);

  return (
    <Portal>
      <Show when={position()}>
        {(pos) => (
          <div
            class="pointer-events-none fixed z-[9999] flex items-center gap-4xs rounded-lg border border-(--style-base-border-active) bg-(--style-panel) px-3xs py-1.5 type-body text-(--style-base-text) shadow-floating-heavy"
            style={{
              left: `${pos().x + 14}px`,
              top: `${pos().y + 14}px`,
            }}
          >
            <span class="flex h-5 min-w-[20px] items-center justify-center rounded-full bg-(--style-button-fill-base) px-1.5 type-badge text-(--style-button-text-base)">
              {collectionDrag.count()}
            </span>
            {collectionDrag.count() === 1 ? "image" : "images"}
          </div>
        )}
      </Show>
    </Portal>
  );
};
