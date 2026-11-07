import type {
  BrowserEditVersion,
  BrowserPresetFile,
  BrowserPresetLayer,
  BrowserSnapshotData,
  BrowserSnapshotRecord,
  BrowserSnapshotsPlatform,
  EditSnapshotInfo,
  SnapshotInfo,
} from "shade-ui/src/types";
import { requestToPromise } from "../indexed-db";

const DB_NAME = "shade-browser-snapshots";
const DB_VERSION = 1;
const STORE = "snapshots";

type StoredBrowserSnapshotRecord = BrowserSnapshotRecord & {
  image_path?: string | null;
};

function openDb(): Promise<IDBDatabase> {
  if (typeof indexedDB === "undefined") {
    throw new Error("indexedDB is required for browser snapshots");
  }
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION);
    request.onerror = () => reject(request.error);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(STORE)) {
        db.createObjectStore(STORE);
      }
    };
    request.onsuccess = () => resolve(request.result);
  });
}

async function withReadStore<T>(
  run: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> {
  const db = await openDb();
  const tx = db.transaction([STORE], "readonly");
  const store = tx.objectStore(STORE);
  try {
    return await requestToPromise(run(store));
  } finally {
    db.close();
  }
}

/** Returns snapshots for the given fingerprint, ordered by display_index. */
async function listBrowserSnapshots(fingerprint: string | null): Promise<SnapshotInfo[]> {
  if (!fingerprint) return [];
  const all = (await withReadStore((store) =>
    store.getAll(),
  )) as StoredBrowserSnapshotRecord[];
  return all
    .filter((r) => recordFingerprint(r) === fingerprint)
    .sort((a, b) => b.created_at - a.created_at)
    .map((r) => ({
      id: r.id,
      display_index: r.display_index,
      created_at: r.created_at,
      is_current: r.is_current,
      peer_origin: null,
    }));
}

async function getLatestBrowserSnapshotInfoMap(
  fingerprints: string[],
): Promise<Map<string, { id: string; created_at: number }>> {
  if (fingerprints.length === 0) return new Map();
  const requested = new Set(fingerprints);
  const all = (await withReadStore((store) =>
    store.getAll(),
  )) as StoredBrowserSnapshotRecord[];
  const latestByFingerprint = new Map<string, { id: string; created_at: number }>();
  for (const record of all) {
    const fingerprint = recordFingerprint(record);
    if (!fingerprint || !requested.has(fingerprint)) continue;
    const existing = latestByFingerprint.get(fingerprint);
    if (!existing || record.created_at > existing.created_at) {
      latestByFingerprint.set(fingerprint, {
        id: record.id,
        created_at: record.created_at,
      });
    }
  }
  return latestByFingerprint;
}

function recordFingerprint(record: StoredBrowserSnapshotRecord): string | null {
  return record.fingerprint ?? record.image_path ?? null;
}

function normalizeSnapshotRecord(
  record: StoredBrowserSnapshotRecord,
): BrowserSnapshotRecord {
  const { image_path: _legacyImagePath, ...rest } = record;
  return {
    ...rest,
    fingerprint: recordFingerprint(record),
  };
}

async function getBrowserSnapshot(id: string): Promise<BrowserSnapshotRecord> {
  const result = await withReadStore((store) => store.get(id));
  if (!result || typeof result !== "object") {
    throw new Error(`snapshot not found: ${id}`);
  }
  return normalizeSnapshotRecord(result as StoredBrowserSnapshotRecord);
}

function isStackLayer(layer: unknown): boolean {
  return typeof layer === "object" && layer !== null && "layer" in layer;
}

export function browserSnapshotRecordToPresetFile(
  record: BrowserSnapshotRecord,
): BrowserPresetFile | null {
  if (!Array.isArray(record.layers) || !record.layers.every(isStackLayer)) {
    return null;
  }
  return {
    version: 1,
    layers: record.layers as BrowserPresetFile["layers"],
    mask_params: record.mask_params ?? {},
    fonts: record.fonts ?? {},
    frame: record.frame ?? null,
    background_color: record.background_color ?? null,
    image_transform: record.image_transform ?? null,
  };
}

/** Returns the current snapshot for the given image fingerprint, or null if none exists. */
async function getBrowserCurrentSnapshot(
  fingerprint: string | null,
): Promise<BrowserSnapshotData | null> {
  if (!fingerprint) return null;
  const all = (await withReadStore((store) =>
    store.getAll(),
  )) as StoredBrowserSnapshotRecord[];
  const current = all.find((r) => r.is_current && recordFingerprint(r) === fingerprint);
  return snapshotDataFromRecord(current ?? null);
}

async function getBrowserLatestSnapshot(
  fingerprint: string | null,
): Promise<BrowserSnapshotData | null> {
  if (!fingerprint) return null;
  const all = (await withReadStore((store) =>
    store.getAll(),
  )) as StoredBrowserSnapshotRecord[];
  const latest = all
    .filter((r) => recordFingerprint(r) === fingerprint)
    .sort((a, b) => b.created_at - a.created_at)[0];
  return snapshotDataFromRecord(latest ?? null);
}

function snapshotDataFromRecord(
  stored: StoredBrowserSnapshotRecord | null,
): BrowserSnapshotData | null {
  if (!stored) return null;
  const record = normalizeSnapshotRecord(stored);
  const file = browserSnapshotRecordToPresetFile(record);
  if (file) return { id: record.id, file };
  return { id: record.id, layers: record.layers as BrowserPresetLayer[] };
}

async function saveBrowserSnapshot(
  file: BrowserEditVersion,
  fingerprint: string | null,
): Promise<EditSnapshotInfo> {
  if (!fingerprint) {
    throw new Error("cannot save a snapshot without a loaded image hash");
  }
  const id = crypto.randomUUID();
  const created_at = Date.now();
  const db = await openDb();
  return new Promise<EditSnapshotInfo>((resolve, reject) => {
    const tx = db.transaction([STORE], "readwrite");
    const store = tx.objectStore(STORE);
    const getAllRequest = store.getAll();
    getAllRequest.onsuccess = () => {
      const existing = getAllRequest.result as StoredBrowserSnapshotRecord[];
      const sameImageRecords = existing.filter(
        (r) => recordFingerprint(r) === fingerprint,
      );
      const maxIndex = sameImageRecords.reduce(
        (max, r) => Math.max(max, r.display_index),
        0,
      );
      for (const record of sameImageRecords) {
        if (record.is_current) {
          store.put({ ...record, is_current: false }, record.id);
        }
      }
      store.put(
        {
          id,
          fingerprint,
          display_index: maxIndex + 1,
          created_at,
          is_current: true,
          layers: file.layers,
          mask_params: file.mask_params ?? {},
          fonts: file.fonts ?? {},
          frame: file.frame ?? null,
          background_color: file.background_color ?? null,
          image_transform: file.image_transform ?? null,
        },
        id,
      );
    };
    getAllRequest.onerror = () => reject(getAllRequest.error);
    tx.oncomplete = () => {
      db.close();
      resolve({ id });
    };
    tx.onerror = () => {
      db.close();
      reject(tx.error);
    };
    tx.onabort = () => {
      db.close();
      reject(tx.error ?? new Error("transaction aborted"));
    };
  });
}

async function persistCurrentBrowserSnapshot(
  file: BrowserEditVersion,
  fingerprint: string | null,
): Promise<EditSnapshotInfo> {
  if (!fingerprint) {
    throw new Error("cannot persist edits without a loaded image hash");
  }
  const created_at = Date.now();
  const db = await openDb();
  return new Promise<EditSnapshotInfo>((resolve, reject) => {
    const tx = db.transaction([STORE], "readwrite");
    const store = tx.objectStore(STORE);
    const getAllRequest = store.getAll();
    getAllRequest.onsuccess = () => {
      const existing = getAllRequest.result as StoredBrowserSnapshotRecord[];
      const sameImageRecords = existing.filter(
        (r) => recordFingerprint(r) === fingerprint,
      );
      const current = sameImageRecords.find((r) => r.is_current);
      const id = current?.id ?? crypto.randomUUID();
      const display_index =
        current?.display_index ??
        sameImageRecords.reduce((max, r) => Math.max(max, r.display_index), 0) + 1;
      for (const record of sameImageRecords) {
        if (record.id !== id && record.is_current) {
          store.put({ ...record, is_current: false }, record.id);
        }
      }
      store.put(
        {
          id,
          fingerprint,
          display_index,
          created_at,
          is_current: true,
          layers: file.layers,
          mask_params: file.mask_params ?? {},
          fonts: file.fonts ?? {},
          frame: file.frame ?? null,
          background_color: file.background_color ?? null,
          image_transform: file.image_transform ?? null,
        },
        id,
      );
      tx.oncomplete = () => {
        db.close();
        resolve({ id });
      };
    };
    getAllRequest.onerror = () => reject(getAllRequest.error);
    tx.onerror = () => {
      db.close();
      reject(tx.error);
    };
    tx.onabort = () => {
      db.close();
      reject(tx.error ?? new Error("transaction aborted"));
    };
  });
}

async function markBrowserSnapshotCurrent(id: string): Promise<void> {
  const db = await openDb();
  return new Promise<void>((resolve, reject) => {
    const tx = db.transaction([STORE], "readwrite");
    const store = tx.objectStore(STORE);
    const getAllRequest = store.getAll();
    getAllRequest.onsuccess = () => {
      const all = getAllRequest.result as StoredBrowserSnapshotRecord[];
      const target = all.find((r) => r.id === id);
      if (!target) {
        reject(new Error(`snapshot not found: ${id}`));
        tx.abort();
        return;
      }
      const targetFingerprint = recordFingerprint(target);
      for (const record of all) {
        if (recordFingerprint(record) !== targetFingerprint) continue;
        const shouldBeCurrent = record.id === id;
        if (record.is_current !== shouldBeCurrent) {
          store.put({ ...record, is_current: shouldBeCurrent }, record.id);
        }
      }
    };
    getAllRequest.onerror = () => reject(getAllRequest.error);
    tx.oncomplete = () => {
      db.close();
      resolve();
    };
    tx.onerror = () => {
      db.close();
      reject(tx.error);
    };
    tx.onabort = () => {
      db.close();
      reject(tx.error ?? new Error("transaction aborted"));
    };
  });
}

export const browserSnapshotsPlatform: BrowserSnapshotsPlatform = {
  listSnapshots: listBrowserSnapshots,
  getLatestSnapshotInfoMap: getLatestBrowserSnapshotInfoMap,
  getSnapshot: getBrowserSnapshot,
  getCurrentSnapshot: getBrowserCurrentSnapshot,
  getLatestSnapshot: getBrowserLatestSnapshot,
  saveSnapshot: saveBrowserSnapshot,
  persistCurrentSnapshot: persistCurrentBrowserSnapshot,
  markSnapshotCurrent: markBrowserSnapshotCurrent,
};
