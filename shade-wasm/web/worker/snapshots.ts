import type {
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
  const all = (await withReadStore((store) =>
    store.getAll(),
  )) as StoredBrowserSnapshotRecord[];
  return all
    .filter((r) => recordFingerprint(r) === fingerprint)
    .sort((a, b) => a.display_index - b.display_index)
    .map((r) => ({
      id: r.id,
      display_index: r.display_index,
      created_at: r.created_at,
      is_current: r.is_current,
      peer_origin: null,
    }));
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
  };
}

/** Returns the current snapshot for the given image fingerprint, or null if none exists. */
async function getBrowserCurrentSnapshot(
  fingerprint: string | null,
): Promise<BrowserSnapshotData | null> {
  const all = (await withReadStore((store) =>
    store.getAll(),
  )) as StoredBrowserSnapshotRecord[];
  const current = all.find((r) => r.is_current && recordFingerprint(r) === fingerprint);
  if (!current) return null;
  const record = normalizeSnapshotRecord(current);
  const file = browserSnapshotRecordToPresetFile(record);
  if (file) return { id: current.id, file };
  return { id: current.id, layers: record.layers as BrowserPresetLayer[] };
}

async function saveBrowserSnapshot(
  file: BrowserPresetFile,
  fingerprint: string | null,
): Promise<EditSnapshotInfo> {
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
  file: BrowserPresetFile,
  fingerprint: string | null,
): Promise<EditSnapshotInfo> {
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
  getSnapshot: getBrowserSnapshot,
  getCurrentSnapshot: getBrowserCurrentSnapshot,
  saveSnapshot: saveBrowserSnapshot,
  persistCurrentSnapshot: persistCurrentBrowserSnapshot,
  markSnapshotCurrent: markBrowserSnapshotCurrent,
};
