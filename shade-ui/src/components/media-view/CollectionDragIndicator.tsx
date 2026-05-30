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
            class="pointer-events-none fixed z-[9999] flex items-center gap-2 rounded-lg border border-[var(--border-active)] bg-[var(--panel-bg)] px-3 py-1.5 text-[12px] font-medium text-[var(--text)] shadow-[0_8px_24px_rgba(0,0,0,0.28)]"
            style={{
              left: `${pos().x + 14}px`,
              top: `${pos().y + 14}px`,
            }}
          >
            <span class="flex h-5 min-w-[20px] items-center justify-center rounded-full bg-[var(--btn-primary-bg)] px-1.5 text-[11px] font-semibold text-[var(--btn-primary-text)]">
              {collectionDrag.count()}
            </span>
            {collectionDrag.count() === 1 ? "image" : "images"}
          </div>
        )}
      </Show>
    </Portal>
  );
};
