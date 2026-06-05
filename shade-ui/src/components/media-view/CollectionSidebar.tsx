import type { Component } from "solid-js";
import { createSignal, For, Show } from "solid-js";
import { useCollectionDrag } from "../../utils/use-collection-drag";
import { useCollections } from "../../utils/use-collections";
import { useMediaItems } from "../../utils/use-media-items";
import { useMediaUi } from "../../utils/use-media-ui";
import { Button } from "../Button";

function formatCount(n: number): string {
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

const SIDEBAR_ITEM_BASE =
  "flex w-full items-center justify-between gap-5xs rounded-md px-4xs py-5xs text-left type-body transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-base-border-active)";
const SIDEBAR_ITEM_ACTIVE = "bg-(--style-base-surface-active) text-(--style-base-text)";
const SIDEBAR_ITEM_INACTIVE =
  "text-(--style-base-text-muted) hover:bg-(--style-base-surface-hover) hover:text-(--style-base-text)";

export const CollectionSidebar: Component = () => {
  const collections = useCollections();
  const mediaItems = useMediaItems();
  const mediaUi = useMediaUi();
  const collectionDrag = useCollectionDrag();
  const [contextMenuId, setContextMenuId] = createSignal<string | null>(null);
  const [contextMenuPos, setContextMenuPos] = createSignal({ x: 0, y: 0 });
  const [renamingId, setRenamingId] = createSignal<string | null>(null);
  let renameInputRef: HTMLInputElement | undefined;

  function handleContextMenu(event: MouseEvent, id: string) {
    event.preventDefault();
    setContextMenuId(id);
    setContextMenuPos({ x: event.clientX, y: event.clientY });
  }

  function closeContextMenu() {
    setContextMenuId(null);
  }

  function startRename(id: string) {
    closeContextMenu();
    setRenamingId(id);
    requestAnimationFrame(() => {
      renameInputRef?.select();
    });
  }

  function commitRename(id: string, value: string) {
    const trimmed = value.trim();
    if (trimmed) {
      void collections.handleRenameCollection(id, trimmed);
    }
    setRenamingId(null);
  }

  return (
    <>
      <Show when={mediaUi.collectionsMobileSidebarOpen()}>
        <div
          class="fixed inset-0 z-30 hidden touch-mobile:block bg-black/40"
          onClick={() => mediaUi.setCollectionsMobileSidebarOpen(false)}
        />
      </Show>
      <div
        class={`flex w-[180px] shrink-0 flex-col border-r border-(--style-base-border) py-2xs pl-2xs touch-mobile:fixed touch-mobile:inset-y-0 touch-mobile:left-0 touch-mobile:z-40 touch-mobile:bg-(--style-panel) touch-mobile:shadow-xl touch-mobile:transition-transform touch-mobile:duration-300 ${
          mediaUi.collectionsMobileSidebarOpen()
            ? "touch-mobile:translate-x-0"
            : "touch-mobile:-translate-x-full"
        }`}
      >
        <div class="flex-1 overflow-y-auto pr-4xs space-y-5xs">
          <Button
            type="button"
            class={`${SIDEBAR_ITEM_BASE} ${
              collections.selectedCollectionId() === null
                ? SIDEBAR_ITEM_ACTIVE
                : SIDEBAR_ITEM_INACTIVE
            }`}
            onClick={() => {
              collections.setSelectedCollectionId(null);
              mediaUi.setCollectionsMobileSidebarOpen(false);
            }}
          >
            All Photos
            <span class="shrink-0 type-caption text-(--style-base-text-faint)">
              {formatCount(mediaItems.availableItemCount())}
            </span>
          </Button>

          <For each={collections.collections()}>
            {(collection) => (
              <Show
                when={renamingId() !== collection.id}
                fallback={
                  <input
                    ref={renameInputRef}
                    type="text"
                    class="my-0.5 h-7 w-full rounded-md border border-(--style-base-border-active) bg-(--style-input) px-4xs type-body text-(--style-base-text) outline-none"
                    value={collection.name}
                    onBlur={(e) => commitRename(collection.id, e.currentTarget.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        commitRename(collection.id, e.currentTarget.value);
                      } else if (e.key === "Escape") {
                        setRenamingId(null);
                      }
                    }}
                  />
                }
              >
                <Button
                  type="button"
                  data-collection-drop-id={collection.id}
                  class={`${SIDEBAR_ITEM_BASE} ${
                    collections.selectedCollectionId() === collection.id
                      ? SIDEBAR_ITEM_ACTIVE
                      : SIDEBAR_ITEM_INACTIVE
                  } ${
                    collectionDrag.active() &&
                    collectionDrag.hoveredCollectionId() === collection.id
                      ? "ring-1 ring-(--style-base-border-active) bg-(--style-base-surface-active)"
                      : ""
                  }`}
                  onClick={() => {
                    collections.setSelectedCollectionId(collection.id);
                    mediaUi.setCollectionsMobileSidebarOpen(false);
                  }}
                  onDblClick={() => startRename(collection.id)}
                  onContextMenu={(e: MouseEvent) => handleContextMenu(e, collection.id)}
                >
                  <span class="flex min-w-0 items-center gap-1.5 truncate">
                    <svg
                      class="shrink-0 opacity-50"
                      width="11"
                      height="11"
                      viewBox="0 0 12 12"
                      fill="none"
                      xmlns="http://www.w3.org/2000/svg"
                    >
                      <rect
                        x="0.5"
                        y="2.5"
                        width="11"
                        height="9"
                        rx="1.5"
                        stroke="currentColor"
                      />
                      <path d="M0.5 5.5H11.5" stroke="currentColor" stroke-width="0.75" />
                      <path
                        d="M3 2.5V1.5C3 1 3.5 0.5 4 0.5H8C8.5 0.5 9 1 9 1.5V2.5"
                        stroke="currentColor"
                        stroke-width="0.75"
                      />
                    </svg>
                    {collection.name}
                  </span>
                  <span class="shrink-0 type-caption text-(--style-base-text-faint)">
                    {collection.item_count}
                  </span>
                </Button>
              </Show>
            )}
          </For>
        </div>

        <div class="px-1.5 pt-5xs">
          <Button
            type="button"
            class={`${SIDEBAR_ITEM_BASE} ${SIDEBAR_ITEM_INACTIVE}`}
            onClick={() => void collections.handleCreateCollection()}
          >
            + New Collection
          </Button>
        </div>

        <Show when={contextMenuId()}>
          {(menuId) => {
            function onClickOutside(e: MouseEvent) {
              if (!(e.target as HTMLElement)?.closest("[data-collection-menu]")) {
                closeContextMenu();
              }
            }
            document.addEventListener("click", onClickOutside, { once: true });

            return (
              <div
                data-collection-menu
                class="fixed z-50 min-w-[120px] rounded-lg border border-(--style-base-border) bg-(--style-panel) py-5xs shadow-floating"
                style={{
                  left: `${contextMenuPos().x}px`,
                  top: `${contextMenuPos().y}px`,
                }}
              >
                <button
                  type="button"
                  class="flex h-7 w-full items-center px-3xs text-left type-control text-(--style-base-text-muted) hover:bg-(--style-base-surface-hover) hover:text-(--style-base-text)"
                  onClick={() => startRename(menuId())}
                >
                  Rename
                </button>
                <button
                  type="button"
                  class="flex h-7 w-full items-center px-3xs text-left type-control text-(--style-danger-text) hover:bg-(--style-base-surface-hover) hover:text-(--style-danger-hover-text)"
                  onClick={() => {
                    const id = menuId();
                    closeContextMenu();
                    void collections.handleDeleteCollection(id);
                  }}
                >
                  Delete
                </button>
              </div>
            );
          }}
        </Show>
      </div>
    </>
  );
};
