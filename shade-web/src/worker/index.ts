/**
 * shade-web worker entry point.
 *
 * Hosts the wasm renderer and dispatches both message protocols:
 *
 *   * Legacy `{ type, requestId, ... }` messages — emitted by the existing
 *     `workerCall` path in ui/bridge/index.ts for the few lifecycle
 *     calls that haven't joined the unified protocol yet (open_image,
 *     render_preview, get_stack).
 *   * Unified `{ kind: "mutation" | "read", request, ... }` envelopes — the
 *     web equivalent of Rust's dispatch_mutation / dispatch_read endpoints.
 *
 * Both flow into the same wasm instance so editor state remains consistent.
 * Results / notifications for the unified protocol go out as `ChannelMessage`
 * objects via postMessage; the legacy protocol keeps its existing
 * `{ type: "X_applied", requestId }` shape.
 */

// The default font is too large (~10 MB) to embed in the wasm bundle, so on the
// web it is fetched lazily at runtime and registered as the preferred default.
// `?url` keeps it out of the JS/wasm bundle — Vite emits it as a separate
// hashed asset served from the app origin.
import notoFontUrl from "../../../shade-lib/assets/NotoSansKR.ttf?url";
import type {
  BrowserEditVersion,
  ChannelMessage,
  EditorMutationRequest,
  MutationRequest,
  ReadRequest,
} from "../ui/types";
import init, * as wasm from "../wasm/shade_wasm.js";
import { browserCollectionsPlatform } from "./collections";
import { browserPresetsPlatform } from "./presets";
import { browserRatingsPlatform } from "./ratings";
import { browserSnapshotsPlatform } from "./snapshots";

declare const self: {
  postMessage(msg: unknown, transferOrOptions?: unknown): void;
  onmessage: ((event: MessageEvent<unknown>) => void) | null;
};

// ── wasm init ────────────────────────────────────────────────────────────────

let initPromise: Promise<void> | null = null;
let rendererPromise: Promise<void> | null = null;
let currentFingerprint: string | null = null;

function ensureWasmReady(): Promise<void> {
  if (initPromise) return initPromise;
  const p = init()
    .then(() => {
      self.postMessage({ type: "ready" });
    })
    .catch((error: unknown) => {
      initPromise = null;
      throw error;
    });
  initPromise = p;
  return p;
}

let defaultFontPromise: Promise<void> | null = null;

/**
 * Fetch the bundled-but-not-embedded default font (Noto Sans KR), register it as
 * the preferred default, and announce it via `fonts_changed` so the picker and
 * new-text seed pick it up. Runs once at worker startup. Non-blocking: text uses
 * the embedded Inter fallback until this resolves. The core keeps system fonts
 * across opened images, so even if this `fonts_changed` is missed, the font
 * reappears on the next `list_fonts`.
 */
function ensureDefaultFontLoaded(): Promise<void> {
  if (defaultFontPromise) return defaultFontPromise;
  const p = (async () => {
    await ensureWasmReady();
    const response = await fetch(notoFontUrl);
    if (!response.ok) {
      throw new Error(`failed to fetch default font: ${response.status}`);
    }
    const bytes = new Uint8Array(await response.arrayBuffer());
    wasm.set_default_font("Noto Sans KR", bytes);
    broadcastLayerStack();
    send({ type: "fonts_changed" });
  })().catch((error: unknown) => {
    // Reset so a later trigger can retry; the Inter fallback keeps text usable.
    defaultFontPromise = null;
    // eslint-disable-next-line no-console
    console.error("[shade-web worker] default font load failed", error);
  });
  defaultFontPromise = p;
  return p;
}

function ensureRendererReady(): Promise<void> {
  if (rendererPromise) return rendererPromise;
  const p = ensureWasmReady()
    .then(() => wasm.init_renderer())
    .then(() => undefined)
    .catch((error: unknown) => {
      rendererPromise = null;
      throw error;
    });
  rendererPromise = p;
  return p;
}

function isRecoverableGpuError(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error);
  return (
    message.includes("async map a buffer") ||
    message.includes("createBuffer failed") ||
    message.includes("device lost") ||
    message.includes("GPUDevice")
  );
}

async function retryWithFreshRenderer<T>(action: () => Promise<T>): Promise<T> {
  try {
    return await action();
  } catch (error) {
    if (!isRecoverableGpuError(error)) throw error;
    rendererPromise = null;
    wasm.reset_renderer();
    await ensureRendererReady();
    return action();
  }
}

// ── Unified protocol helpers ────────────────────────────────────────────────

function send(msg: ChannelMessage) {
  self.postMessage(msg);
}

function broadcastLayerStack() {
  send({ type: "layer_stack_snapshot", stack: JSON.parse(wasm.layer_stack_info_json()) });
}

function currentEditVersion(): BrowserEditVersion {
  return JSON.parse(wasm.stack_snapshot_json()) as BrowserEditVersion;
}

/** Persist the document and broadcast the new stack. */
async function commitEditorChange() {
  if (currentFingerprint) {
    await browserSnapshotsPlatform.persistCurrentSnapshot(
      currentEditVersion(),
      currentFingerprint,
    );
  }
  broadcastLayerStack();
}

/** A document load applied everything except the masks it reports, which
 * are left empty; fail loudly once the document is committed. */
function throwMaskErrors(maskErrors: string[]) {
  if (maskErrors.length > 0) throw new Error(maskErrors.join("; "));
}

/** Apply an editor mutation in the shared Rust core (which records undo
 * history), then commit it. */
async function edit(request: object) {
  const maskErrors = wasm.mutate(JSON.stringify(request));
  await commitEditorChange();
  throwMaskErrors(maskErrors);
}

async function handleMutation(request: MutationRequest): Promise<void> {
  await ensureWasmReady();
  switch (request.type) {
    case "stamp_brush_mask":
      // Brush dabs only change mask pixels: no snapshot broadcast, persist or
      // undo step per dab; `end_brush_stroke` records the stroke.
      wasm.mutate_live(JSON.stringify(request));
      return;
    case "end_brush_stroke":
      wasm.record_history_step();
      await commitEditorChange();
      return;
    // ── Presets / snapshots (IndexedDB + core) ──────────────────────────
    case "save_preset":
      await browserPresetsPlatform.savePreset(
        request.name,
        JSON.parse(wasm.current_preset_json()),
      );
      send({ type: "preset_list_changed" });
      return;
    case "save_preset_from_json":
      await browserPresetsPlatform.savePreset(
        request.name,
        JSON.parse(wasm.parse_preset_json(request.json)),
      );
      send({ type: "preset_list_changed" });
      return;
    case "rename_preset":
      await browserPresetsPlatform.renamePreset(request.old_name, request.new_name);
      send({ type: "preset_list_changed" });
      return;
    case "delete_preset":
      await browserPresetsPlatform.deletePreset(request.name);
      send({ type: "preset_list_changed" });
      return;
    case "load_preset": {
      const preset = await browserPresetsPlatform.loadPreset(request.name);
      await edit({ type: "apply_preset", json: JSON.stringify(preset) });
      return;
    }
    case "apply_preset_snapshot": {
      const preset = await browserPresetsPlatform.loadPreset(request.name);
      const maskErrors = wasm.mutate(
        JSON.stringify({ type: "apply_preset", json: JSON.stringify(preset) }),
      );
      await browserSnapshotsPlatform.saveSnapshot(
        currentEditVersion(),
        currentFingerprint,
      );
      broadcastLayerStack();
      throwMaskErrors(maskErrors);
      return;
    }
    case "save_snapshot": {
      const info = await browserSnapshotsPlatform.saveSnapshot(
        currentEditVersion(),
        currentFingerprint,
      );
      send({
        type: "snapshot_saved",
        fingerprint: currentFingerprint,
        id: info.id,
      });
      return;
    }
    case "load_snapshot": {
      const record = await browserSnapshotsPlatform.getSnapshot(request.id);
      if (record.fingerprint !== currentFingerprint) {
        throw new Error(`unknown snapshot id: ${request.id}`);
      }
      const maskErrors = wasm.mutate(
        JSON.stringify({ type: "load_edit_version", json: JSON.stringify(record) }),
      );
      await browserSnapshotsPlatform.markSnapshotCurrent(request.id);
      broadcastLayerStack();
      throwMaskErrors(maskErrors);
      return;
    }
    // ── Collections (IndexedDB) ─────────────────────────────────────────
    case "create_collection": {
      const collection = await browserCollectionsPlatform.createCollection(
        request.library_id,
        request.name,
      );
      send({ type: "collection_created", collection });
      send({ type: "collection_list_changed" });
      return;
    }
    case "rename_collection":
      await browserCollectionsPlatform.renameCollection(
        request.collection_id,
        request.name,
      );
      send({ type: "collection_changed", collection_id: request.collection_id });
      return;
    case "delete_collection":
      await browserCollectionsPlatform.deleteCollection(request.collection_id);
      send({ type: "collection_list_changed" });
      return;
    case "reorder_collection":
      await browserCollectionsPlatform.reorderCollection(
        request.collection_id,
        request.new_position,
      );
      send({ type: "collection_list_changed" });
      return;
    case "add_to_collection":
      await browserCollectionsPlatform.addToCollection(
        request.collection_id,
        request.fingerprints,
      );
      send({ type: "collection_changed", collection_id: request.collection_id });
      return;
    case "remove_from_collection":
      await browserCollectionsPlatform.removeFromCollection(
        request.collection_id,
        request.fingerprints,
      );
      send({ type: "collection_changed", collection_id: request.collection_id });
      return;
    // ── Media metadata (IndexedDB) ──────────────────────────────────────
    case "set_media_rating":
      await browserRatingsPlatform.setRating(request.fingerprint, request.rating);
      send({ type: "media_metadata_changed", fingerprints: [request.fingerprint] });
      return;
    case "set_media_tags":
      await browserRatingsPlatform.setTags(request.fingerprint, request.tags);
      send({ type: "media_metadata_changed", fingerprints: [request.fingerprint] });
      return;
    // ── Every other mutation is a pure editor mutation of the Rust core ─
    default:
      await edit(request satisfies EditorMutationRequest);
  }
}

async function handleRead(readId: number, request: ReadRequest): Promise<void> {
  try {
    await ensureWasmReady();
    let kind: string;
    let value: unknown;
    switch (request.type) {
      case "list_media_ratings":
        kind = "media_ratings";
        value = await browserRatingsPlatform.listRatings(request.fingerprints);
        break;
      case "list_presets":
        kind = "presets";
        value = await browserPresetsPlatform.listPresets();
        break;
      case "list_snapshots":
        kind = "snapshots";
        value = await browserSnapshotsPlatform.listSnapshots(currentFingerprint);
        break;
      case "list_collections":
        kind = "collections";
        value = await browserCollectionsPlatform.listCollections(request.library_id);
        break;
      case "list_collection_items":
        kind = "collection_items";
        value = await browserCollectionsPlatform.listCollectionItems(
          request.collection_id,
        );
        break;
      case "get_preset_json": {
        const preset = await browserPresetsPlatform.loadPreset(request.name);
        kind = "preset_json";
        value = JSON.stringify(preset);
        break;
      }
      case "get_snapshot_preset_json": {
        const snapshot = await browserSnapshotsPlatform.getLatestSnapshot(
          request.fingerprint ?? currentFingerprint,
        );
        kind = "snapshot_preset_json";
        value =
          snapshot && "file" in snapshot
            ? wasm.edit_version_preset_json(JSON.stringify(snapshot.file))
            : null;
        break;
      }
      case "list_fonts": {
        kind = "fonts";
        value = JSON.parse(wasm.list_fonts_json());
        break;
      }
      default: {
        const exhaustive: never = request;
        void exhaustive;
        throw new Error(`shade-web worker: unhandled read type`);
      }
    }
    send({ type: "read_response", read_id: readId, kind, value, done: true });
  } catch (err) {
    send({
      type: "read_failed",
      read_id: readId,
      message: err instanceof Error ? err.message : String(err),
    });
  }
}

// ── Legacy protocol — kept for lifecycle ops that haven't joined the
//    unified Transport yet (open_image, render_preview, etc.).
async function handleLegacy(msg: Record<string, unknown>): Promise<void> {
  const requestId =
    typeof msg.requestId === "number" ? (msg.requestId as number) : undefined;
  try {
    switch (msg.type) {
      case "init":
        await ensureWasmReady();
        self.postMessage({ type: "ready" });
        break;
      case "load_image_encoded": {
        await ensureWasmReady();
        if (!(msg.bytes instanceof ArrayBuffer)) {
          throw new Error("load_image_encoded expects ArrayBuffer payload");
        }
        const info = await wasm.load_image_encoded(
          new Uint8Array(msg.bytes),
          (msg.fileName as string | null) ?? null,
        );
        currentFingerprint =
          typeof info.fingerprint === "string" && info.fingerprint.length > 0
            ? info.fingerprint
            : null;
        self.postMessage({
          type: "image_loaded",
          requestId,
          layerCount: info.layer_count,
          canvasWidth: info.canvas_width,
          canvasHeight: info.canvas_height,
          source_bit_depth: info.source_bit_depth,
          fingerprint: info.fingerprint,
        });
        break;
      }
      case "get_stack": {
        await ensureWasmReady();
        self.postMessage({
          type: "stack",
          requestId,
          data: wasm.layer_stack_info_json(),
        });
        break;
      }
      case "render_preview": {
        const frame = await retryWithFreshRenderer(async () => {
          await ensureRendererReady();
          return wasm.render_preview_rgba((msg.request as unknown) ?? null);
        });
        const pixels =
          frame.pixels instanceof Uint8Array
            ? frame.pixels
            : Uint8Array.from(frame.pixels);
        self.postMessage(
          {
            type: "preview_rendered",
            requestId,
            pixels,
            width: frame.width,
            height: frame.height,
          },
          { transfer: [pixels.buffer] },
        );
        break;
      }
      default:
        throw new Error(`unsupported legacy worker message: ${String(msg.type)}`);
    }
  } catch (error) {
    self.postMessage({
      type: "error",
      requestId,
      message: error instanceof Error ? error.message : String(error),
    });
  }
}

self.onmessage = (event: MessageEvent<unknown>) => {
  const data = event.data as Record<string, unknown>;
  // Unified protocol envelopes have `kind: "mutation" | "read"`.
  if (data.kind === "mutation") {
    handleMutation(data.request as MutationRequest).catch((err) => {
      // eslint-disable-next-line no-console
      console.error("[shade-web worker] mutation failed", err);
    });
    return;
  }
  if (data.kind === "read") {
    void handleRead(data.readId as number, data.request as ReadRequest);
    return;
  }
  // Otherwise it's a legacy `{ type, requestId, ... }` message.
  void handleLegacy(data);
};

// Start fetching the default font as soon as the worker spins up. Non-blocking —
// everything works with the embedded Inter fallback until it lands.
void ensureDefaultFontLoaded();
