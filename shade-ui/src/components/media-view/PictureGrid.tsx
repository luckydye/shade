import type { Component } from "solid-js";
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  Show,
  untrack,
} from "solid-js";
import {
  collectionFingerprintForItem,
  dragSourceForItem,
  formatModificationMonth,
  type MediaGridRow,
  mediaItemKey,
  modificationMonthKey,
} from "../../utils/media-utils";
import { useCollectionDrag } from "../../utils/use-collection-drag";
import type { MediaItem } from "../../utils/use-library-items";
import { usePinchGesture } from "../../utils/use-pinch-gesture";
import { MediaTile } from "./MediaTile";

const GRID_GAP = 6;
const MOBILE_GRID_GAP = 2;
const TILE_LABEL_HEIGHT = 24;
const HEADER_ROW_HEIGHT = 40;
const OVERSCAN_ROWS = 5;
const THUMBNAIL_MEMORY_BUFFER_SIZE = 192;
export const PICTURE_GRID_ZOOM_LEVELS = [80, 100, 120, 160, 200, 260, 320] as const;
const MOBILE_PICTURE_GRID_ZOOM_LEVELS = [56, 72, 88, 112, 140, 180, 240] as const;

export type PictureGridProps = {
  zoomIndex: number;
  activeMediaItemId: string | null;
  items: MediaItem[];
  selectedMediaItemIdSet: Set<string>;
  focusedItemId: string | null;
  onOpenItem: (item: MediaItem, src: string | null) => void;
  onToggleSelection: (itemId: string) => void;
  onRangeSelect: (itemId: string, itemIds: string[]) => void;
  onFocusItem: (itemId: string) => void;
  onZoomDelta?: (delta: number) => void;
};

export const PictureGrid: Component<PictureGridProps> = (props) => {
  const collectionDrag = useCollectionDrag();
  const [viewportHeight, setViewportHeight] = createSignal(0);
  const [viewportWidth, setViewportWidth] = createSignal(0);
  const [scrollTop, setScrollTop] = createSignal(0);
  const [anchorItemId, setAnchorItemId] = createSignal<string | null>(null);
  const [anchorRowOffset, setAnchorRowOffset] = createSignal(0);
  const [isScrolling, setIsScrolling] = createSignal(false);
  const [scrollRef, setScrollRef] = createSignal<HTMLDivElement | null>(null);
  const thumbnailMemoryBuffer = new Map<string, string>();
  let scrollLabelTimeout: ReturnType<typeof setTimeout> | undefined;
  usePinchGesture({
    target: scrollRef,
    onDelta: (delta) => props.onZoomDelta?.(delta),
  });

  const thumbnailBufferKey = (item: MediaItem) =>
    `${mediaItemKey(item)}::snapshot:${item.metadata.latestSnapshotId ?? "none"}::ev:${item.metadata.latestSnapshotCreatedAt ?? "none"}::modified:${item.modifiedAt ?? "none"}`;

  const getBufferedThumbnailSrc = (item: MediaItem) => {
    const key = thumbnailBufferKey(item);
    const url = thumbnailMemoryBuffer.get(key);
    if (!url) {
      return undefined;
    }
    thumbnailMemoryBuffer.delete(key);
    thumbnailMemoryBuffer.set(key, url);
    return url;
  };

  const rememberThumbnailSrc = (item: MediaItem, src: string) => {
    const key = thumbnailBufferKey(item);
    thumbnailMemoryBuffer.delete(key);
    thumbnailMemoryBuffer.set(key, src);
    while (thumbnailMemoryBuffer.size > THUMBNAIL_MEMORY_BUFFER_SIZE) {
      const oldestKey = thumbnailMemoryBuffer.keys().next().value;
      if (typeof oldestKey !== "string") {
        throw new Error("thumbnail memory buffer is out of sync");
      }
      const oldestSrc = thumbnailMemoryBuffer.get(oldestKey);
      if (!oldestSrc) {
        throw new Error("thumbnail memory buffer entry is missing");
      }
      thumbnailMemoryBuffer.delete(oldestKey);
      if (oldestSrc.startsWith("blob:")) {
        URL.revokeObjectURL(oldestSrc);
      }
    }
  };

  const tileMinWidth = createMemo(() => {
    if (viewportWidth() < 640) {
      return MOBILE_PICTURE_GRID_ZOOM_LEVELS[props.zoomIndex] ?? 112;
    }
    return PICTURE_GRID_ZOOM_LEVELS[props.zoomIndex] ?? 160;
  });

  const gridGap = createMemo(() => (viewportWidth() < 640 ? MOBILE_GRID_GAP : GRID_GAP));
  const columns = createMemo(() =>
    Math.max(1, Math.floor((viewportWidth() + gridGap()) / (tileMinWidth() + gridGap()))),
  );

  const tileWidth = createMemo(() => {
    const width = viewportWidth();
    const columnCount = columns();
    if (width <= 0) {
      return tileMinWidth();
    }
    return (width - gridGap() * (columnCount - 1)) / columnCount;
  });

  const tileRowHeight = createMemo(() => {
    const labelHeight = viewportWidth() < 768 ? 0 : TILE_LABEL_HEIGHT;
    return tileWidth() + labelHeight;
  });
  const rowHeight = (row: MediaGridRow) =>
    row.kind === "date" ? HEADER_ROW_HEIGHT : tileRowHeight();
  const displayedItems = createMemo(() => props.items);
  const itemsById = createMemo(
    () => new Map(displayedItems().map((item) => [mediaItemKey(item), item])),
  );
  const displayedItemIds = createMemo(() => displayedItems().map(mediaItemKey));
  const showSelectionControls = createMemo(() => props.selectedMediaItemIdSet.size > 0);

  const gridRows = createMemo<MediaGridRow[]>(() => {
    const rows: MediaGridRow[] = [];
    const currentColumns = columns();
    let lastDateKey: string | null = null;
    let currentRow: string[] = [];
    for (const item of displayedItems()) {
      const dateKey = modificationMonthKey(item.modifiedAt);
      if (lastDateKey !== dateKey) {
        if (currentRow.length > 0) {
          rows.push({ kind: "items", ids: currentRow });
          currentRow = [];
        }
        rows.push({ kind: "date", modifiedAt: item.modifiedAt });
        lastDateKey = dateKey;
      }
      currentRow.push(mediaItemKey(item));
      if (currentRow.length === currentColumns) {
        rows.push({ kind: "items", ids: currentRow });
        currentRow = [];
      }
    }
    if (currentRow.length > 0) {
      rows.push({ kind: "items", ids: currentRow });
    }
    return rows;
  });

  const stableGridRows = createMemo<MediaGridRow[]>((previous) => {
    const next = gridRows();
    if (!previous) return next;
    let allSame = next.length === previous.length;
    const result = next.map((row, i) => {
      const prev = previous[i];
      if (!prev || prev.kind !== row.kind) {
        allSame = false;
        return row;
      }
      if (row.kind === "date" && prev.kind === "date") {
        if (row.modifiedAt === prev.modifiedAt) return prev;
        allSame = false;
        return row;
      }
      if (row.kind === "items" && prev.kind === "items") {
        if (
          row.ids.length === prev.ids.length &&
          row.ids.every((id, j) => id === prev.ids[j])
        ) {
          return prev;
        }
        allSame = false;
        return row;
      }
      allSame = false;
      return row;
    });
    return allSame ? previous : result;
  });

  const rowOffsets = createMemo(() => {
    const rows = stableGridRows();
    const offsets: number[] = [];
    let offset = 0;
    rows.forEach((row, index) => {
      offsets.push(offset);
      offset += rowHeight(row);
      if (index < rows.length - 1) {
        offset += gridGap();
      }
    });
    return offsets;
  });

  const updateScrollAnchor = (top: number) => {
    const rows = untrack(stableGridRows);
    const offsets = untrack(rowOffsets);
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      if (offsets[i] + rowHeight(row) > top) {
        if (row.kind === "items") {
          setAnchorItemId(row.ids[0]);
          setAnchorRowOffset(top - offsets[i]);
        } else {
          for (let j = i + 1; j < rows.length; j++) {
            const next = rows[j];
            if (next.kind === "items") {
              setAnchorItemId(next.ids[0]);
              setAnchorRowOffset(0);
              break;
            }
          }
        }
        break;
      }
    }
  };

  createEffect(
    on(columns, (_cols, prevCols) => {
      if (prevCols === undefined) return;
      const anchor = untrack(anchorItemId);
      if (!anchor) return;
      const rows = untrack(stableGridRows);
      const offsets = untrack(rowOffsets);
      const rowHeight = untrack(tileRowHeight);
      const offset = untrack(anchorRowOffset);
      for (let i = 0; i < rows.length; i++) {
        const row = rows[i];
        if (row.kind === "items" && row.ids.includes(anchor)) {
          const newTop = offsets[i] + Math.min(offset, rowHeight - 1);
          const element = scrollRef();
          if (!element) return;
          element.scrollTop = newTop;
          setScrollTop(newTop);
          break;
        }
      }
    }),
  );

  const totalHeight = createMemo(() => {
    const rows = stableGridRows();
    if (rows.length === 0) {
      return 0;
    }
    const offsets = rowOffsets();
    const lastRow = rows[rows.length - 1];
    return offsets[offsets.length - 1] + rowHeight(lastRow);
  });

  const visibleRowRange = createMemo(() => {
    const rows = stableGridRows();
    const offsets = rowOffsets();
    const height = viewportHeight();
    const top = scrollTop();
    if (rows.length === 0 || height <= 0) {
      return { start: 0, end: 0 };
    }
    let start = 0;
    while (start < rows.length) {
      const rowTop = offsets[start];
      const rowBottom = rowTop + rowHeight(rows[start]);
      if (rowBottom >= top) {
        break;
      }
      start += 1;
    }
    let end = start;
    while (end < rows.length) {
      const rowTop = offsets[end];
      if (rowTop > top + height) {
        break;
      }
      end += 1;
    }
    return {
      start: Math.max(0, start - OVERSCAN_ROWS),
      end: Math.min(rows.length, end + OVERSCAN_ROWS),
    };
  });

  const visibleRows = createMemo(() =>
    stableGridRows().slice(visibleRowRange().start, visibleRowRange().end),
  );
  const offsetY = createMemo(() => rowOffsets()[visibleRowRange().start] ?? 0);
  const gridTemplateColumns = createMemo(() => `repeat(${columns()}, minmax(0, 1fr))`);
  const containerHeight = createMemo(() =>
    stableGridRows().length === 0 ? 0 : totalHeight(),
  );

  const scrollLabel = createMemo(() => {
    const id = anchorItemId();
    if (!id) return "";
    const item = itemsById().get(id);
    if (!item) return "";
    return formatModificationMonth(item.modifiedAt);
  });

  const tooltipTop = createMemo(() => {
    const total = totalHeight();
    const viewport = viewportHeight();
    const top = scrollTop();
    if (total <= viewport || viewport <= 0) return viewport / 2;
    const thumbHeight = Math.max(40, (viewport * viewport) / total);
    const thumbRange = viewport - thumbHeight;
    const scrollRange = total - viewport;
    return Math.round((top / scrollRange) * thumbRange + thumbHeight / 2);
  });

  createEffect(() => {
    const element = scrollRef();
    if (!(element instanceof HTMLDivElement)) {
      return;
    }
    const updateViewport = () => {
      setViewportHeight(element.clientHeight);
      setViewportWidth(element.clientWidth);
    };
    updateViewport();
    const observer = new ResizeObserver(updateViewport);
    observer.observe(element);
    onCleanup(() => {
      observer.disconnect();
    });
  });

  const handleScroll = (event: Event & { currentTarget: HTMLDivElement }) => {
    const top = event.currentTarget.scrollTop;
    setScrollTop(top);
    updateScrollAnchor(top);
    setIsScrolling(true);
    clearTimeout(scrollLabelTimeout);
    scrollLabelTimeout = setTimeout(() => setIsScrolling(false), 1000);
  };

  const scrollFocusedItemIntoView = (id: string | null) => {
    if (!id) return;
    const rows = stableGridRows();
    const offsets = rowOffsets();
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      if (row.kind !== "items" || !row.ids.includes(id)) continue;
      const rowTop = offsets[i];
      const rowBottom = rowTop + rowHeight(row);
      const container = scrollRef();
      if (!container) return;
      const viewTop = scrollTop();
      const viewBottom = viewTop + viewportHeight();
      if (rowTop < viewTop) {
        container.scrollTop = rowTop - 4;
        setScrollTop(rowTop - 4);
      } else if (rowBottom > viewBottom) {
        const newTop = rowBottom - viewportHeight() + 4;
        container.scrollTop = newTop;
        setScrollTop(newTop);
      }
      break;
    }
  };

  onCleanup(() => {
    clearTimeout(scrollLabelTimeout);
    for (const src of thumbnailMemoryBuffer.values()) {
      if (src.startsWith("blob:")) {
        URL.revokeObjectURL(src);
      }
    }
    thumbnailMemoryBuffer.clear();
  });

  createEffect(on(() => props.focusedItemId, scrollFocusedItemIntoView));

  const handleKeyDown = (event: KeyboardEvent) => {
    const direction =
      event.key === "ArrowUp"
        ? "up"
        : event.key === "ArrowDown"
          ? "down"
          : event.key === "ArrowLeft"
            ? "left"
            : event.key === "ArrowRight"
              ? "right"
              : null;
    if (!direction) return;

    const ids = displayedItemIds();
    if (ids.length === 0) return;

    let index = props.focusedItemId ? ids.indexOf(props.focusedItemId) : -1;
    if (index === -1) {
      props.onFocusItem(ids[0]);
      event.preventDefault();
      return;
    }

    switch (direction) {
      case "left":
        index -= 1;
        break;
      case "right":
        index += 1;
        break;
      case "up":
        index -= columns();
        break;
      case "down":
        index += columns();
        break;
    }

    if (index >= 0 && index < ids.length) {
      props.onFocusItem(ids[index]);
      event.preventDefault();
    }
  };

  const handleTilePointerDown = (item: MediaItem, event: PointerEvent) => {
    if (event.pointerType !== "mouse" || event.button !== 0) {
      return;
    }
    const selected = props.selectedMediaItemIdSet;
    const draggedItems =
      selected.size > 0 && selected.has(mediaItemKey(item))
        ? displayedItems().filter((candidate) => selected.has(mediaItemKey(candidate)))
        : [item];
    const dragItems = draggedItems
      .map((candidate) => {
        const source = dragSourceForItem(candidate);
        const fingerprint = collectionFingerprintForItem(candidate);
        return source && fingerprint ? { ...source, fingerprint } : null;
      })
      .filter(
        (
          entry,
        ): entry is {
          path: string;
          filename: string;
          remote: boolean;
          fingerprint: string;
        } => entry !== null,
      );
    if (dragItems.length === 0) {
      return;
    }
    collectionDrag.beginDrag(dragItems, event.clientX, event.clientY);
  };

  const renderRows = () => (
    <div
      style={{
        height: `${containerHeight()}px`,
        position: "relative",
      }}
    >
      <div
        class="grid"
        style={{
          gap: `${gridGap()}px`,
          "grid-template-columns": gridTemplateColumns(),
          left: "0",
          position: "absolute",
          right: "0",
          top: "0",
          transform: `translateY(${offsetY()}px)`,
          "overflow-anchor": "none",
        }}
      >
        <For each={visibleRows()}>
          {(row) =>
            row.kind === "date" ? (
              <h2
                class="px-1 col-span-full flex items-center text-xs font-semibold uppercase tracking-[0.03em] text-[var(--text-subtle)] @max-[140px]:text-[10px]"
                style={{ height: `${HEADER_ROW_HEIGHT}px` }}
              >
                {formatModificationMonth(row.modifiedAt)}
              </h2>
            ) : (
              <For each={row.ids}>
                {(id) => {
                  const item = () => itemsById().get(id);
                  return (
                    <Show when={item()}>
                      <div
                        class="min-w-0"
                        style={{
                          height: `${tileRowHeight()}px`,
                          "overflow-anchor": "none",
                        }}
                      >
                        <MediaTile
                          item={item()!}
                          cachedSrc={getBufferedThumbnailSrc(item()!)}
                          active={props.activeMediaItemId === id}
                          selected={props.selectedMediaItemIdSet.has(id)}
                          focused={props.focusedItemId === id}
                          showSelectionControls={showSelectionControls()}
                          onThumbnailLoaded={(src) => rememberThumbnailSrc(item()!, src)}
                          onActivate={(src) => {
                            props.onOpenItem(item()!, src);
                          }}
                          onToggleSelection={() => props.onToggleSelection(id)}
                          onShiftSelect={() =>
                            props.onRangeSelect(id, displayedItemIds())
                          }
                          onFocus={() => props.onFocusItem(id)}
                          onDragHandlePointerDown={(event) =>
                            handleTilePointerDown(item()!, event)
                          }
                        />
                      </div>
                    </Show>
                  );
                }}
              </For>
            )
          }
        </For>
      </div>
    </div>
  );

  return (
    <div class="@container relative flex-1 min-h-0">
      <div
        ref={setScrollRef}
        class="media-scroll absolute inset-0 overflow-y-auto p-4 touch-mobile:p-1 @max-[140px]:px-2 @max-[140px]:py-3 outline-none"
        style={{ "overflow-anchor": "none" }}
        onScroll={handleScroll}
        onKeyDown={handleKeyDown}
        tabIndex={0}
      >
        {renderRows()}
      </div>
      <Show when={isScrolling() && scrollLabel()}>
        <div
          class="pointer-events-none absolute right-4 z-20 -translate-y-1/2 rounded-md bg-[var(--panel-bg)] px-2.5 py-1 text-[11px] font-semibold text-[var(--text)] shadow-md ring-1 ring-[var(--border-medium)] @max-[140px]:right-0 @max-[140px]:translate-x-[calc(100%+0.5rem)] @max-[140px]:text-left"
          style={{ top: `${tooltipTop()}px` }}
        >
          {scrollLabel()}
        </div>
      </Show>
    </div>
  );
};
