import * as bridge from "../bridge/index";
import type { MediaLibrary } from "../types";
import { normalizeModifiedAt } from "../utils";
import type { MediaItem } from "./use-library-items";
import { useOpenImage } from "./use-open-image";

export type LibraryEntry = MediaLibrary;

export type MediaGridRow =
  | { kind: "date"; modifiedAt: number | null }
  | { kind: "items"; ids: string[] };

export type OpenMediaMode = "append" | "replace";

export function resolveLocalThumbnailSrc(
  path: string,
  latestSnapshotId: string | null,
  signal: AbortSignal,
): Promise<string> {
  return bridge.resolveLocalThumbnailSrc(path, latestSnapshotId, signal);
}

export function resetLocalThumbnailFailure(path: string): void {
  bridge.resetLocalThumbnailFailure(path);
}

export function targetAcceptsTextInput(target: EventTarget | null) {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  return (
    target.isContentEditable ||
    target.closest("input, textarea, select, [contenteditable='true']") !== null
  );
}

export function targetUsesOwnFocus(target: EventTarget | null) {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  return (
    target.closest("button, input, textarea, select, a, [contenteditable='true']") !==
    null
  );
}

export function normalizeFilenameFilter(value: string): string[] {
  return value
    .split(",")
    .map((part) => part.trim().toLocaleLowerCase())
    .filter((part) => part !== "");
}

export function filterMediaItemsByFilename(items: MediaItem[], filters: string[]) {
  if (filters.length === 0) {
    return items;
  }
  const nameLower = (item: MediaItem) => item.name.toLocaleLowerCase();
  return items.filter((item) =>
    filters.every(
      (filter) =>
        nameLower(item).includes(filter) ||
        item.metadata.tags.some((tag) => tag.toLocaleLowerCase().includes(filter)),
    ),
  );
}

export function modificationMonthKey(modifiedAt: number | null | undefined) {
  const normalized = normalizeModifiedAt(modifiedAt);
  if (normalized === null) {
    return "unknown";
  }
  const date = new Date(normalized);
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, "0");
  return `${year}-${month}`;
}

export function formatModificationMonth(modifiedAt: number | null | undefined) {
  const normalized = normalizeModifiedAt(modifiedAt);
  if (normalized === null) {
    return "Unknown";
  }
  return new Intl.DateTimeFormat(undefined, {
    year: "numeric",
    month: "long",
  }).format(new Date(normalized));
}

export function mediaItemKey(item: MediaItem) {
  return `local:${item.id}`;
}

export function collectionFingerprintForItem(item: MediaItem): string {
  return item.fingerprint ?? item.path;
}

export function loadItemSrc(item: MediaItem, signal: AbortSignal): Promise<string> {
  return resolveLocalThumbnailSrc(item.path, item.metadata.latestSnapshotId, signal);
}

export async function openMediaItem(
  item: MediaItem,
  libraryId: string,
  src: string | null,
  mode: OpenMediaMode = "replace",
) {
  const activeMediaSelection = {
    libraryId,
    itemId: mediaItemKey(item),
    fingerprint: item.fingerprint,
    modifiedAt: item.modifiedAt,
    rating: item.metadata.rating,
    baseRating: item.metadata.baseRating,
  };
  await useOpenImage().open(item.path, src, activeMediaSelection, mode);
}
