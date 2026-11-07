import type { Component, Setter } from "solid-js";
import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { useMediaItems } from "../../utils/use-media-items";
import { useMediaLibrary } from "../../utils/use-media-library";
import { useMediaLibraryList } from "../../utils/use-media-library-list";
import { useMediaUi } from "../../utils/use-media-ui";
import { Button } from "../Button";

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export const LibrarySelector: Component<{
  filenameFilter: string;
  setFilenameFilter: Setter<string>;
  canZoomIn: boolean;
  canZoomOut: boolean;
  onZoomIn: () => void;
  onZoomOut: () => void;
}> = (props) => {
  const mediaItems = useMediaItems();
  const mediaLibrary = useMediaLibrary();
  const mediaUi = useMediaUi();
  const { addMediaLibrary, removeMediaLibrary, pickDirectory } = useMediaLibraryList();

  const [showLibraryActions, setShowLibraryActions] = createSignal(false);

  let libraryActionsRef: HTMLDivElement | undefined;

  onMount(() => {
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) {
        throw new Error("pointer event target must be a node");
      }
      if (showLibraryActions() && !libraryActionsRef?.contains(target)) {
        setShowLibraryActions(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.key === "Escape") {
        setShowLibraryActions(false);
      }
    };
    document.addEventListener("pointerdown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    onCleanup(() => {
      document.removeEventListener("pointerdown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    });
  });

  async function withSubmitting(fn: () => Promise<void>) {
    if (mediaUi.isSubmitting()) return;
    mediaUi.setIsSubmitting(true);
    mediaUi.setError(null);
    try {
      await fn();
    } catch (err) {
      mediaUi.setError(toErrorMessage(err));
    } finally {
      mediaUi.setIsSubmitting(false);
    }
  }

  async function handleAddLibrary() {
    await withSubmitting(async () => {
      const handle = await pickDirectory();
      if (handle === null) return;
      const library = await addMediaLibrary(handle);
      await mediaLibrary.refetchLibraries();
      mediaLibrary.setSelectedLibraryId(library.id);
      await mediaItems.refetchItems();
    });
  }

  async function handleRemoveLibrary() {
    const library = mediaLibrary.selectedLibrary();
    if (!library) return;
    await withSubmitting(async () => {
      await removeMediaLibrary(library.id);
      await mediaLibrary.refetchLibraries();
    });
  }

  async function handleRefreshLibrary() {
    await withSubmitting(() => mediaItems.refetchItems());
  }

  return (
    <div class="relative flex w-full flex-wrap items-center gap-3xs">
      <div class="relative gap-4xs flex flex-1 overflow-x-auto">
        <For each={mediaLibrary.libraryEntries()}>
          {(library) => (
            <Button
              type="button"
              onClick={() => mediaLibrary.setSelectedLibraryId(library.id)}
              class={`inline-flex h-7 shrink-0 items-center rounded-full border px-2xs type-tab transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) ${
                mediaLibrary.selectedLibraryId() === library.id
                  ? "style-border-active style-surface-active style-text"
                  : "style-border-subtle style-surface-subtle style-text-muted hover:style-border hover:style-text"
              }`}
            >
              <span class="block max-w-[140px] overflow-hidden text-ellipsis">
                {library.name}
              </span>
            </Button>
          )}
        </For>
        <Button
          type="button"
          class="inline-flex h-7 shrink-0 items-center rounded-full border w-auto border-dashed style-border style-surface-subtle px-3xs type-icon leading-none style-text-muted transition-colors hover:style-border-active hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) touch-mobile:hidden"
          disabled={mediaUi.isSubmitting()}
          onClick={() => void handleAddLibrary()}
          aria-label="Add library"
        >
          +
        </Button>
      </div>
      <div class="relative flex items-center gap-4xs" ref={libraryActionsRef}>
        <Show when={mediaLibrary.selectedLibrary()}>
          <label class="block w-full w-56 touch-mobile:hidden">
            <input
              type="text"
              value={props.filenameFilter}
              onInput={(event) => props.setFilenameFilter(event.currentTarget.value)}
              class="h-8 w-full rounded-md border style-border style-surface-input px-4xs type-input style-text outline-none transition-colors placeholder:style-text-faint focus-visible:ring-1 focus-visible:ring-(--style-border-active) touch-mobile:h-10 touch-mobile:rounded-full touch-mobile:px-2xs touch-mobile:text-base"
              placeholder="Search names or tags"
              aria-label="Search names or tags"
            />
          </label>
          <div class="flex items-center gap-0.5 touch-mobile:hidden">
            <Button
              type="button"
              class="h-8 rounded-md px-3xs type-control style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40 min-w-7 px-1.5 type-input leading-none"
              disabled={!props.canZoomOut}
              onClick={props.onZoomOut}
              aria-label="Decrease thumbnail size"
            >
              -
            </Button>
            <Button
              type="button"
              class="h-8 rounded-md px-3xs type-control style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40 min-w-7 px-1.5 type-input leading-none"
              disabled={!props.canZoomIn}
              onClick={props.onZoomIn}
              aria-label="Increase thumbnail size"
            >
              +
            </Button>
          </div>
        </Show>

        <Button
          type="button"
          class="h-8 rounded-md px-3xs type-control style-text-muted transition-colors hover:style-border-active hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40 min-w-8 px-4xs type-icon leading-none"
          disabled={mediaUi.isSubmitting() || !mediaLibrary.selectedLibrary()}
          aria-label="Library actions"
          aria-haspopup="menu"
          aria-expanded={showLibraryActions() ? "true" : "false"}
          onClick={() => setShowLibraryActions((current) => !current)}
        >
          •••
        </Button>
        <Show when={showLibraryActions()}>
          <div
            role="menu"
            class="absolute right-0 top-full z-10 mt-4xs min-w-36 rounded-lg border style-border style-surface-header p-5xs shadow-floating-md"
          >
            <Button
              type="button"
              role="menuitem"
              class="flex h-8 w-full items-center rounded-md px-3xs text-left type-control style-text-muted transition-colors hover:style-surface-hover hover:style-text focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-active) disabled:opacity-40"
              disabled={mediaUi.isSubmitting()}
              onClick={() => {
                setShowLibraryActions(false);
                void handleRefreshLibrary();
              }}
            >
              Refresh
            </Button>
            <Button
              type="button"
              role="menuitem"
              class="flex h-8 w-full items-center rounded-md px-3xs text-left type-control text-(--style-text-danger) transition-colors hover:style-surface-hover hover:text-(--style-text-danger-hover) focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-border-danger-hover) disabled:opacity-40"
              disabled={mediaUi.isSubmitting()}
              onClick={() => {
                setShowLibraryActions(false);
                void handleRemoveLibrary();
              }}
            >
              Remove Collection
            </Button>
          </div>
        </Show>
      </div>
    </div>
  );
};
