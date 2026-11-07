import { type Accessor, createResource, type Resource } from "solid-js";
import * as bridge from "../bridge/index";
import type { LibraryImage } from "../types";
import { normalizeModifiedAt, normalizeRating, normalizeTags } from "../utils";

export type MediaItemMetadata = {
  hasSnapshots: boolean;
  latestSnapshotId: string | null;
  latestSnapshotCreatedAt: number | null;
  baseRating: number | null;
  rating: number | null;
  tags: string[];
};

export type MediaItem = {
  id: string;
  name: string;
  path: string;
  fingerprint: string | null;
  modifiedAt: number | null;
  metadata: MediaItemMetadata;
};

export type LibraryData = {
  libraryId: string | null;
  items: MediaItem[];
  isComplete: boolean;
  error: string | null;
};

function pictureName(path: string) {
  return path.split("/").pop() ?? path;
}

function localMediaItem(image: LibraryImage): MediaItem {
  return {
    id: image.path,
    name: image.name || pictureName(image.path),
    path: image.path,
    fingerprint: image.fingerprint,
    modifiedAt: normalizeModifiedAt(image.modified_at),
    metadata: {
      hasSnapshots: image.metadata?.has_snapshots ?? false,
      latestSnapshotId: image.metadata?.latest_snapshot_id ?? null,
      latestSnapshotCreatedAt: image.metadata?.latest_snapshot_created_at ?? null,
      baseRating: normalizeRating(image.metadata?.rating),
      rating: normalizeRating(image.metadata?.rating),
      tags: normalizeTags(image.metadata?.tags),
    },
  };
}

function mediaRatingId(item: MediaItem) {
  return item.fingerprint ?? item.path;
}

function withMediaItemRating(item: MediaItem, rating: number | null): MediaItem {
  return {
    ...item,
    metadata: {
      ...item.metadata,
      rating,
    },
  };
}

async function applyStoredRatings(items: MediaItem[]) {
  const ratings = await bridge.listMediaRatings(items.map(mediaRatingId));
  return items.map((item) => {
    const storedRating = ratings[mediaRatingId(item)];
    if (storedRating === undefined) {
      return item;
    }
    return withMediaItemRating(item, normalizeRating(storedRating));
  });
}

async function loadCachedItems(libraryId: string | null): Promise<MediaItem[]> {
  if (!libraryId) return [];
  return applyStoredRatings(
    (await bridge.getCachedLocalLibraryItems(libraryId)).map(localMediaItem),
  );
}

export async function loadLibraryData(libraryId: string | null): Promise<LibraryData> {
  if (!libraryId) {
    return { libraryId, items: [], isComplete: true, error: null };
  }
  try {
    const listing = await bridge.loadLocalLibraryItemsCachedOrRemote(libraryId);
    return {
      libraryId,
      items: await applyStoredRatings(listing.items.map(localMediaItem)),
      isComplete: listing.is_complete,
      error: null,
    };
  } catch (error) {
    return {
      libraryId,
      items: [],
      isComplete: true,
      error: error instanceof Error ? error.message : String(error),
    };
  }
}

export function useLibraryItems(libraryId: Accessor<string | null>): {
  items: Resource<LibraryData | undefined>;
  cached: Resource<MediaItem[] | undefined>;
  refetch: () => Promise<void>;
} {
  const [items, { refetch: refetchItems }] = createResource(libraryId, loadLibraryData);
  const [cached, { refetch: refetchCached }] = createResource(libraryId, loadCachedItems);
  return {
    items,
    cached,
    refetch: async () => {
      await Promise.all([refetchItems(), refetchCached()]);
    },
  };
}
