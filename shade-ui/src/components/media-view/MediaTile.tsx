import type { Component } from "solid-js";
import { createEffect, createSignal, onCleanup, onMount, Show } from "solid-js";
import {
  resetCameraThumbnailFailure,
  resetLocalThumbnailFailure,
} from "../../utils/media-utils";
import { scheduleThumbnailLoad } from "../../utils/thumbnail-scheduler";
import { useCollectionDrag } from "../../utils/use-collection-drag";
import type { MediaItem } from "../../utils/use-library-items";
import { Button } from "../Button";
import { MediaRating } from "../MediaRating";

type MediaTileProps = {
  item: MediaItem;
  cachedSrc?: string;
  active?: boolean;
  selected?: boolean;
  focused?: boolean;
  showSelectionControls?: boolean;
  disableThumbnailLoad?: boolean;
  onActivate: (src: string | null) => void;
  onThumbnailLoaded?: (src: string) => void;
  onToggleSelection: () => void;
  onShiftSelect: () => void;
  onFocus?: () => void;
  onDragHandlePointerDown?: (event: PointerEvent) => void;
};

export const MediaTile: Component<MediaTileProps> = (props) => {
  const collectionDrag = useCollectionDrag();
  const [isIntersecting, setIsIntersecting] = createSignal(false);
  const [src, setSrc] = createSignal<string | undefined>(undefined);
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [loadRequestVersion, setLoadRequestVersion] = createSignal(0);
  let containerRef: HTMLDivElement | undefined;
  let isLoadingSrc = false;

  const loadErrorSummary = () => {
    const error = loadError();
    if (!error) {
      return null;
    }
    const normalized = error.replace(/\s+/g, " ").trim();
    return normalized.length > 96 ? `${normalized.slice(0, 93)}...` : normalized;
  };

  onMount(() => {
    const observer = new IntersectionObserver(
      ([entry]) => {
        setIsIntersecting(entry.isIntersecting);
      },
      { rootMargin: "0px" },
    );
    if (containerRef) {
      observer.observe(containerRef);
    }
    onCleanup(() => observer.disconnect());
  });

  createEffect((prevIdentity: string | undefined) => {
    const identity = `${props.item.modifiedAt ?? "none"}::${props.item.metadata.latestSnapshotId ?? "none"}::${props.item.metadata.latestSnapshotCreatedAt ?? "none"}`;
    const cachedSrc = props.cachedSrc;
    if (prevIdentity !== undefined && prevIdentity !== identity) {
      if (cachedSrc && src() !== cachedSrc) {
        setLoadError(null);
        setSrc(cachedSrc);
      } else if (!cachedSrc) {
        setSrc(undefined);
        setLoadError(null);
        setLoadRequestVersion((v) => v + 1);
      }
    } else if (cachedSrc && src() !== cachedSrc) {
      setLoadError(null);
      setSrc(cachedSrc);
    }
    return identity;
  }, undefined);

  createEffect(() => {
    loadRequestVersion();
    if (
      props.disableThumbnailLoad ||
      !isIntersecting() ||
      props.cachedSrc ||
      src() ||
      isLoadingSrc
    ) {
      return;
    }
    const controller = new AbortController();
    setLoadError(null);
    isLoadingSrc = true;
    void scheduleThumbnailLoad(props.item, controller.signal)
      .then((nextSrc) => {
        setSrc(nextSrc);
        props.onThumbnailLoaded?.(nextSrc);
      })
      .catch((error) => {
        if (controller.signal.aborted) {
          return;
        }
        console.error("thumbnail load failed", props.item, error);
        setLoadError(error instanceof Error ? error.message : String(error));
      })
      .finally(() => {
        isLoadingSrc = false;
      });
    onCleanup(() => {
      controller.abort();
      isLoadingSrc = false;
    });
  });
  function handleClick(event: MouseEvent & { currentTarget: HTMLButtonElement }) {
    // A pointer drag that ended on this tile (e.g. dropped back onto itself)
    // still fires a click — ignore it so the tile isn't also opened/selected.
    if (collectionDrag.consumeClickGuard()) {
      return;
    }
    props.onFocus?.();
    if (event.shiftKey) {
      props.onShiftSelect();
      return;
    }
    if (event.metaKey || event.ctrlKey) {
      props.onToggleSelection();
      return;
    }
    if (!src()) {
      if (props.item.kind === "local") {
        if (props.item.path.startsWith("ccapi://")) {
          resetCameraThumbnailFailure(props.item.path);
        } else {
          resetLocalThumbnailFailure(props.item.path);
        }
      }
      setLoadError(null);
      setLoadRequestVersion((current) => current + 1);
    }
    props.onActivate(src() ?? null);
  }

  const isHighlighted = () => props.active || props.selected;
  const keyboardFocusClass = () =>
    props.focused
      ? "ring-2 ring-(--style-base-border-active) ring-offset-2 ring-offset-surface"
      : "";
  const buttonClass = () =>
    `group flex w-full min-w-0 flex-col rounded-md text-left focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-base-border-active) @max-[140px]:border-(--style-base-border-subtle) @max-[140px]:bg-(--style-base-surface-subtle) ${
      isHighlighted()
        ? "border border-(--style-base-border-active) bg-(--style-base-surface-active)"
        : loadError()
          ? "border-red-500/50 bg-(--style-base-surface-subtle)"
          : "border-transparent hover:border-(--style-base-border) hover:bg-(--style-base-surface-hover) data-[pressed=true]:bg-(--style-base-surface-active)"
    } ${keyboardFocusClass()}`;

  return (
    <div
      ref={(element) => {
        containerRef = element;
      }}
      class="relative w-full min-w-0"
    >
      <Button
        type="button"
        class={buttonClass()}
        onClick={handleClick}
        aria-pressed={isHighlighted() ? "true" : "false"}
        title={loadError() ?? props.item.name}
        draggable={false}
        onPointerDown={(event: PointerEvent) => props.onDragHandlePointerDown?.(event)}
      >
        <div class="relative aspect-square w-full overflow-hidden rounded-lg bg-(--style-base-surface)">
          {!src() && !loadError() && (
            <div class="h-full w-full animate-pulse bg-(--style-base-surface-hover)" />
          )}
          {src() && (
            <img
              src={src()}
              alt={props.item.name}
              class="h-full w-full object-contain transition-opacity group-hover:opacity-90"
              loading="lazy"
              draggable={false}
            />
          )}
          {loadError() && (
            <div class="absolute inset-0 flex flex-col items-center justify-end rounded-lg bg-gradient-to-t from-black/90 via-black/70 to-transparent px-4xs pb-4xs text-center">
              <span class="type-label text-red-400">Thumbnail failed</span>
              <span class="mt-5xs line-clamp-3 type-caption leading-4 text-red-200/90">
                {loadErrorSummary()}
              </span>
            </div>
          )}
          <Show when={props.item.metadata.rating !== null}>
            <MediaRating
              rating={props.item.metadata.rating}
              readOnly
              class="pointer-events-none absolute bottom-1.5 left-1/2 -translate-x-1/2 drop-shadow-label"
            />
          </Show>
        </div>
        <div class="w-full min-w-0 items-center gap-5xs touch-mobile:hidden my-5xs px-5xs flex @max-[140px]:hidden">
          <span
            class={`block min-w-0 flex-1 overflow-hidden whitespace-nowrap text-ellipsis type-caption ${isHighlighted() ? "text-(--style-base-text)" : "text-(--style-base-text-faint)"}`}
          >
            {props.item.name}
          </span>
          {props.item.metadata.hasSnapshots && (
            <div class="h-2 w-2 shrink-0 rounded-full bg-blue-400/90 shadow-sm" />
          )}
        </div>
      </Button>
      <Show when={props.showSelectionControls}>
        <button
          type="button"
          class={`absolute left-2.5 top-2.5 z-10 flex h-4 w-4 items-center justify-center rounded-sm border transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-(--style-base-border-active) ${
            props.selected
              ? "border-(--style-base-border-active) bg-(--style-base-surface-active) text-(--style-base-text)"
              : "border-white/45 bg-black/35 text-transparent hover:border-white/70"
          }`}
          aria-label={
            props.selected ? `Deselect ${props.item.name}` : `Select ${props.item.name}`
          }
          aria-pressed={props.selected ? "true" : "false"}
          onClick={(event) => {
            event.preventDefault();
            event.stopPropagation();
            if (event.shiftKey) {
              props.onShiftSelect();
            } else {
              props.onToggleSelection();
            }
          }}
        >
          <span class="type-micro leading-none">✓</span>
        </button>
      </Show>
    </div>
  );
};
