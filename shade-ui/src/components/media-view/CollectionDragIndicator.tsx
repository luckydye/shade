import type { Component } from "solid-js";
import { Show } from "solid-js";
import { Portal } from "solid-js/web";
import { isTauriRuntime } from "../../utils";
import { useCollectionDrag } from "../../utils/use-collection-drag";

// Cursor-following badge shown while dragging media tiles onto collections.
// Only rendered on hosts without a native OS drag image (web); Tauri's native
// drag-out already paints its own numbered drag preview.
export const CollectionDragIndicator: Component = () => {
  const collectionDrag = useCollectionDrag();
  const position = () =>
    isTauriRuntime() || !collectionDrag.active() ? null : collectionDrag.dragPosition();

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
