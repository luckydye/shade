import type {
  BrowserPresetFile,
  BrowserPresetsPlatform,
  PresetInfo,
} from "shade-ui/src/types";
import cleanWarmPresetJson from "../../../shade-ui/src/bundled-presets/clean-warm.json?raw";
import filmPresetJson from "../../../shade-ui/src/bundled-presets/film.json?raw";
import { requestToPromise } from "../indexed-db";

const DB_NAME = "shade-browser-presets";
const DB_VERSION = 1;
const PRESETS_STORE = "presets";

type BrowserPresetRecord = {
  name: string;
  file: BrowserPresetFile;
  created_at?: number;
};

const BUNDLED_PRESETS = [
  {
    name: "Clean Warm",
    json: cleanWarmPresetJson,
  },
  {
    name: "Film",
    json: filmPresetJson,
  },
] as const;

function openDb(): Promise<IDBDatabase> {
  if (typeof indexedDB === "undefined") {
    throw new Error("indexedDB is required for browser presets");
  }
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION);
    request.onerror = () => reject(request.error);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(PRESETS_STORE)) {
        db.createObjectStore(PRESETS_STORE);
      }
    };
    request.onsuccess = () => resolve(request.result);
  });
}

async function withStore<T>(
  mode: IDBTransactionMode,
  run: (store: IDBObjectStore) => Promise<T>,
): Promise<T> {
  const db = await openDb();
  const tx = db.transaction([PRESETS_STORE], mode);
  const store = tx.objectStore(PRESETS_STORE);
  try {
    const result = await run(store);
    await new Promise<void>((resolve, reject) => {
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
    return result;
  } finally {
    db.close();
  }
}

function normalizePresetName(name: string) {
  const trimmed = name.trim();
  if (trimmed.length === 0) {
    throw new Error("preset name cannot be empty");
  }
  if (trimmed.includes("/") || trimmed.includes("\\") || trimmed.includes("..")) {
    throw new Error("preset name contains invalid path characters");
  }
  return trimmed;
}

function assertPresetFile(file: BrowserPresetFile, name: string): BrowserPresetFile {
  if (file.version !== 1) {
    throw new Error(`unsupported preset version: ${file.version}`);
  }
  if (!Array.isArray(file.layers)) {
    throw new Error(`invalid preset file: ${name}`);
  }
  return file;
}

function bundledPresetFile(name: string): BrowserPresetFile | null {
  const entry = BUNDLED_PRESETS.find((preset) => preset.name === name);
  if (!entry) return null;
  return assertPresetFile(JSON.parse(entry.json) as BrowserPresetFile, name);
}

async function listBrowserPresets(): Promise<PresetInfo[]> {
  const records = await withStore("readonly", async (store) => {
    const result = await requestToPromise(store.getAll());
    if (!Array.isArray(result)) {
      throw new Error("preset store returned an invalid result");
    }
    return result as BrowserPresetRecord[];
  });
  const userPresets = records.map((record) => ({
    name: normalizePresetName(record.name),
    created_at: record.created_at ?? 0,
    source: "user" as const,
    read_only: false,
  }));
  const userNames = new Set(userPresets.map((preset) => preset.name));
  const bundledPresets = BUNDLED_PRESETS.filter(
    (preset) => !userNames.has(preset.name),
  ).map((preset) => ({
    name: preset.name,
    created_at: 0,
    source: "bundled" as const,
    read_only: true,
  }));
  return [...bundledPresets, ...userPresets].sort((left, right) =>
    left.name.localeCompare(right.name),
  );
}

async function saveBrowserPreset(
  name: string,
  file: BrowserPresetFile,
): Promise<PresetInfo> {
  const normalizedName = normalizePresetName(name);
  assertPresetFile(file, normalizedName);
  await withStore("readwrite", async (store) => {
    await requestToPromise(
      store.put(
        {
          name: normalizedName,
          file,
          created_at: Date.now(),
        } satisfies BrowserPresetRecord,
        normalizedName,
      ),
    );
  });
  return {
    name: normalizedName,
    created_at: Date.now(),
    source: "user",
    read_only: false,
  };
}

async function renameBrowserPreset(
  oldName: string,
  newName: string,
): Promise<PresetInfo> {
  const normalizedOld = normalizePresetName(oldName);
  const normalizedNew = normalizePresetName(newName);
  if (normalizedOld === normalizedNew) {
    return {
      name: normalizedOld,
      created_at: Date.now(),
      source: "user",
      read_only: false,
    };
  }
  return withStore("readwrite", async (store) => {
    const result = await requestToPromise(store.get(normalizedOld));
    if (typeof result !== "object" || result === null) {
      if (bundledPresetFile(normalizedOld)) {
        throw new Error(`cannot rename bundled preset: ${normalizedOld}`);
      }
      throw new Error(`preset not found: ${normalizedOld}`);
    }
    const record = result as Partial<BrowserPresetRecord>;
    if (!record.file) {
      throw new Error(`invalid preset record: ${normalizedOld}`);
    }
    const existingNew = await requestToPromise(store.get(normalizedNew));
    if (typeof existingNew === "object" && existingNew !== null) {
      throw new Error(`preset already exists: ${normalizedNew}`);
    }
    await requestToPromise(
      store.put(
        {
          name: normalizedNew,
          file: record.file,
          created_at: Date.now(),
        } satisfies BrowserPresetRecord,
        normalizedNew,
      ),
    );
    await requestToPromise(store.delete(normalizedOld));
    return {
      name: normalizedNew,
      created_at: Date.now(),
      source: "user",
      read_only: false,
    };
  });
}

async function loadBrowserPreset(name: string): Promise<BrowserPresetFile> {
  const normalizedName = normalizePresetName(name);
  const result = await withStore("readonly", async (store) =>
    requestToPromise(store.get(normalizedName)),
  );
  if (typeof result !== "object" || result === null) {
    const bundled = bundledPresetFile(normalizedName);
    if (bundled) return bundled;
    throw new Error(`preset not found: ${normalizedName}`);
  }
  const record = result as Partial<BrowserPresetRecord>;
  if (record.name !== normalizedName || typeof record.file !== "object" || !record.file) {
    throw new Error(`invalid preset file: ${normalizedName}`);
  }
  return assertPresetFile(record.file, normalizedName);
}

async function deleteBrowserPreset(name: string): Promise<void> {
  const normalizedName = normalizePresetName(name);
  const result = await withStore("readonly", async (store) =>
    requestToPromise(store.get(normalizedName)),
  );
  if (
    (typeof result !== "object" || result === null) &&
    bundledPresetFile(normalizedName)
  ) {
    throw new Error(`cannot delete bundled preset: ${normalizedName}`);
  }
  if (typeof result !== "object" || result === null) {
    throw new Error(`preset not found: ${normalizedName}`);
  }
  await withStore("readwrite", async (store) => {
    await requestToPromise(store.delete(normalizedName));
  });
}

export const browserPresetsPlatform: BrowserPresetsPlatform = {
  listPresets: listBrowserPresets,
  savePreset: saveBrowserPreset,
  renamePreset: renameBrowserPreset,
  loadPreset: loadBrowserPreset,
  deletePreset: deleteBrowserPreset,
};
