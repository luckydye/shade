import { requestToPromise, withStores } from "../indexed-db";

const DB_NAME = "shade-browser-ratings";
const DB_VERSION = 2;
const RATINGS_STORE = "ratings";
const TAGS_STORE = "tags";

function openDb(): Promise<IDBDatabase> {
  if (typeof indexedDB === "undefined") {
    throw new Error("indexedDB is required for browser ratings");
  }
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION);
    request.onerror = () => reject(request.error);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(RATINGS_STORE)) {
        db.createObjectStore(RATINGS_STORE);
      }
      if (!db.objectStoreNames.contains(TAGS_STORE)) {
        db.createObjectStore(TAGS_STORE);
      }
    };
    request.onsuccess = () => resolve(request.result);
  });
}

function validateRating(rating: number | null): number | null {
  if (rating === null) return null;
  if (!Number.isInteger(rating) || rating < 1 || rating > 5) {
    throw new Error(`rating out of range: ${rating}`);
  }
  return rating;
}

function normalizeTags(tags: string[]): string[] {
  return [...new Set(tags.map((tag) => tag.trim()).filter(Boolean))].sort();
}

export async function listBrowserRatings(ids: string[]): Promise<Record<string, number>> {
  if (ids.length === 0) {
    return {};
  }
  return withStores(openDb, [RATINGS_STORE], "readonly", async (stores) => {
    const results = await Promise.all(
      ids.map((id) => requestToPromise<unknown>(stores[RATINGS_STORE].get(id))),
    );
    const ratings: Record<string, number> = {};
    for (let i = 0; i < ids.length; i++) {
      const id = ids[i];
      const value = results[i];
      if (id !== undefined && typeof value === "number") {
        ratings[id] = value;
      }
    }
    return ratings;
  });
}

export async function setBrowserRating(id: string, rating: number | null): Promise<void> {
  const normalized = validateRating(rating);
  await withStores(openDb, [RATINGS_STORE], "readwrite", async (stores) => {
    if (normalized === null) {
      await requestToPromise(stores[RATINGS_STORE].delete(id));
    } else {
      await requestToPromise(stores[RATINGS_STORE].put(normalized, id));
    }
  });
}

export async function listBrowserTags(ids: string[]): Promise<Record<string, string[]>> {
  if (ids.length === 0) {
    return {};
  }
  return withStores(openDb, [TAGS_STORE], "readonly", async (stores) => {
    const results = await Promise.all(
      ids.map((id) => requestToPromise<unknown>(stores[TAGS_STORE].get(id))),
    );
    const tags: Record<string, string[]> = {};
    for (let i = 0; i < ids.length; i++) {
      const id = ids[i];
      const value = results[i];
      if (id !== undefined && Array.isArray(value)) {
        tags[id] = normalizeTags(
          value.filter((tag): tag is string => typeof tag === "string"),
        );
      }
    }
    return tags;
  });
}

export async function setBrowserTags(id: string, tags: string[]): Promise<void> {
  await withStores(openDb, [TAGS_STORE], "readwrite", async (stores) => {
    await requestToPromise(stores[TAGS_STORE].put(normalizeTags(tags), id));
  });
}

export const browserRatingsPlatform = {
  listRatings: listBrowserRatings,
  setRating: setBrowserRating,
  listTags: listBrowserTags,
  setTags: setBrowserTags,
};
