/**
 * Bridge between the UI and its host: editor mutations/reads go through the
 * worker transport (`./channel`), DOM-gated and main-thread work goes through
 * the host hooks (`./host`).
 */

import type {
  ArtboardBackgroundColor,
  BrowserDirectoryHandle,
  Collection,
  CollectionItem,
  EditSnapshotInfo,
  FontInfo,
  FrameValues,
  GradientMaskParams,
  ImageTransformValues,
  LibraryImage,
  LibraryImageListing,
  MediaLibrary,
  NewLayerKind,
  MediaRatingParams,
  OpenImageInfo,
  PresetInfo,
  PreviewFrame,
  PreviewRequest,
  SnapshotInfo,
  StackInfo,
  TextStylePatch,
  TextTransformValues,
} from "../types";
import { onChannelMessage, sendMutation, sendRead } from "./channel";
import { getHostHooks } from "./host";

export function renderPreview(request?: PreviewRequest): Promise<PreviewFrame> {
  return getHostHooks().renderPreview(request);
}

export function openImage(path: string): Promise<OpenImageInfo> {
  return getHostHooks().openImage(path);
}

export function prepareImageOpen(path: string): Promise<void> {
  return getHostHooks().prepareImageOpen(path);
}

export function exportImage(path: string): Promise<void> {
  return getHostHooks().exportImage(path);
}

export function pickDirectory(): Promise<BrowserDirectoryHandle | null> {
  return getHostHooks().pickDirectory();
}

export function pickExportTarget(): Promise<string | null> {
  return getHostHooks().pickExportTarget();
}

/** Open an image from a File object — works for both file picker and drag-and-drop. */
export function openImageFile(file: File): Promise<OpenImageInfo> {
  return getHostHooks().openImageFile(file);
}

export function getLayerStack(): Promise<StackInfo> {
  return getHostHooks().getLayerStack();
}

export async function applyEdit(params: Record<string, unknown>): Promise<void> {
  await sendMutation({ type: "apply_edit", ...params });
  return;
}

export async function setLayerVisible(idx: number, visible: boolean): Promise<void> {
  await sendMutation({ type: "set_layer_visible", layer_idx: idx, visible });
  return;
}

export async function setLayerOpacity(idx: number, opacity: number): Promise<void> {
  await sendMutation({ type: "set_layer_opacity", layer_idx: idx, opacity });
  return;
}

export async function renameLayer(idx: number, name: string | null): Promise<void> {
  await sendMutation({ type: "rename_layer", layer_idx: idx, name });
  return;
}

export async function deleteLayer(idx: number): Promise<void> {
  await sendMutation({ type: "delete_layer", layer_idx: idx });
  return;
}

export async function moveLayer(fromIdx: number, toIdx: number): Promise<void> {
  // New idx is derivable from from/to; callers use getMovedLayerIndex().
  await sendMutation({ type: "move_layer", from_idx: fromIdx, to_idx: toIdx });
}

export async function groupLayer(idx: number): Promise<void> {
  await sendMutation({ type: "group_layer", layer_idx: idx });
}

export async function ungroup(groupIdx: number): Promise<void> {
  await sendMutation({ type: "ungroup", group_idx: groupIdx });
}

export async function setGroupCollapsed(groupIdx: number, collapsed: boolean): Promise<void> {
  await sendMutation({ type: "set_group_collapsed", group_idx: groupIdx, collapsed });
}

export function listMediaLibraries(): Promise<MediaLibrary[]> {
  return getHostHooks().listMediaLibraries();
}

export function addMediaLibrary(handle: BrowserDirectoryHandle): Promise<MediaLibrary> {
  return getHostHooks().addMediaLibrary(handle);
}

export function removeMediaLibrary(id: string): Promise<void> {
  return getHostHooks().removeMediaLibrary(id);
}

export function getCachedLocalLibraryItems(libraryId: string): Promise<LibraryImage[]> {
  return getHostHooks().getCachedLocalLibraryItems(libraryId);
}

export function loadLocalLibraryItemsCachedOrRemote(
  libraryId: string,
): Promise<LibraryImageListing> {
  return getHostHooks().loadLocalLibraryItemsCachedOrRemote(libraryId);
}

export function resolveLocalThumbnailSrc(
  path: string,
  latestSnapshotId: string | null,
  signal: AbortSignal,
): Promise<string> {
  return getHostHooks().resolveLocalThumbnailSrc(path, latestSnapshotId, signal);
}

export function resetLocalThumbnailFailure(path: string): void {
  getHostHooks().resetLocalThumbnailFailure(path);
}

export async function listPresets(): Promise<PresetInfo[]> {
  return sendRead<PresetInfo[]>({ type: "list_presets" }, "presets");
}

export async function savePreset(name: string): Promise<void> {
  await sendMutation({ type: "save_preset", name });
  // The new preset's metadata is delivered via the PresetListChanged
  // channel notification; callers no longer receive a PresetInfo here.
  return;
}

export async function getSnapshotPresetJson(
  fingerprint: string | null,
): Promise<string | null> {
  if (!fingerprint) return null;
  return sendRead<string | null>(
    { type: "get_snapshot_preset_json", fingerprint },
    "snapshot_preset_json",
  );
}

export async function serializeCurrentPreset(): Promise<string> {
  const tempName = "__clipboard_serialize__";
  await sendMutation({ type: "save_preset", name: tempName });
  const json = await sendRead<string>(
    { type: "get_preset_json", name: tempName },
    "preset_json",
  );
  await sendMutation({ type: "delete_preset", name: tempName });
  return json;
}

export async function savePresetFromJson(name: string, json: string): Promise<void> {
  await sendMutation({ type: "save_preset_from_json", name, json });
  return;
}

export async function renamePreset(oldName: string, newName: string): Promise<void> {
  await sendMutation({ type: "rename_preset", old_name: oldName, new_name: newName });
  return;
}

export async function deletePreset(name: string): Promise<void> {
  await sendMutation({ type: "delete_preset", name });
  return;
}

export async function loadPreset(name: string): Promise<void> {
  await sendMutation({ type: "load_preset", name });
  return;
}

export async function applyPresetSnapshot(
  name: string,
): Promise<EditSnapshotInfo | undefined> {
  await sendMutation({ type: "apply_preset_snapshot", name });
  // Snapshot id is no longer returned through invoke; a future
  // `SnapshotSaved` ChannelMessage will surface it for callers that need it.
  return;
}

export async function saveSnapshot(): Promise<EditSnapshotInfo | undefined> {
  await sendMutation({ type: "save_snapshot" });
  // Snapshot id surfaces through the SnapshotSaved channel notification.
  return;
}

export async function listSnapshots(
  _fingerprint?: string | null,
): Promise<SnapshotInfo[]> {
  return sendRead<SnapshotInfo[]>({ type: "list_snapshots" }, "snapshots");
}

export async function listMediaRatings(ids: string[]): Promise<Record<string, number>> {
  if (ids.length === 0) {
    return {};
  }
  return sendRead<Record<string, number>>(
    { type: "list_media_ratings", fingerprints: ids },
    "media_ratings",
  );
}

export async function setMediaRating(params: MediaRatingParams): Promise<void> {
  await sendMutation({
    type: "set_media_rating",
    fingerprint: params.fingerprint,
    rating: params.rating,
  });
  return;
}

/**
 * Applies the current snapshot for the given fingerprint to the already-loaded image.
 * Returns true if a snapshot was applied, false if there was nothing to restore.
 */
export function restoreCurrentBrowserSnapshot(fingerprint: string): Promise<boolean> {
  return getHostHooks().restoreCurrentBrowserSnapshot(fingerprint);
}

export async function loadSnapshot(id: string): Promise<void> {
  await sendMutation({ type: "load_snapshot", id });
  return;
}

export async function undo(): Promise<void> {
  await sendMutation({ type: "undo" });
}

export async function redo(): Promise<void> {
  await sendMutation({ type: "redo" });
}

/** Make the current document the undo baseline (after opening an image). */
export async function resetHistory(): Promise<void> {
  await sendMutation({ type: "reset_history" });
}

export async function replaceStack(layersJson: string): Promise<void> {
  await sendMutation({ type: "replace_stack", layers_json: layersJson });
  return;
}

export async function addLayer(kind: NewLayerKind): Promise<number> {
  await sendMutation({ type: "add_layer", kind });
  // New layer is always appended; the LayerStackSnapshot will surface the
  // exact index. Callers should use `state.layers.length - 1` after the
  // snapshot has been applied.
  return -1;
}

// ── Text layers & fonts ────────────────────────────────────────────────

export async function addTextLayer(
  content: string,
  fontId: number,
  sizePx: number,
): Promise<number> {
  await sendMutation({
    type: "add_text_layer",
    content,
    font_id: fontId,
    size_px: sizePx,
  });
  // Always appended; LayerStackSnapshot lands before the mutation resolves,
  // so callers derive the idx from `state.layers.length - 1`.
  return -1;
}

export async function updateTextContent(
  layerIdx: number,
  content: string,
): Promise<void> {
  await sendMutation({
    type: "update_text_content",
    layer_idx: layerIdx,
    content,
  });
}

export async function updateTextStyle(
  layerIdx: number,
  patch: TextStylePatch,
): Promise<void> {
  await sendMutation({
    type: "update_text_style",
    layer_idx: layerIdx,
    ...patch,
  } as Parameters<typeof sendMutation>[0]);
}

export async function setTextTransform(
  layerIdx: number,
  transform: TextTransformValues,
): Promise<void> {
  await sendMutation({
    type: "set_text_transform",
    layer_idx: layerIdx,
    tx: transform.tx,
    ty: transform.ty,
    scale_x: transform.scale_x,
    scale_y: transform.scale_y,
    rotation: transform.rotation,
  });
}

export async function setImageTransform(
  layerIdx: number,
  transform: ImageTransformValues,
): Promise<void> {
  await sendMutation({
    type: "set_image_transform",
    layer_idx: layerIdx,
    tx: transform.tx,
    ty: transform.ty,
    scale_x: transform.scale_x,
    scale_y: transform.scale_y,
    rotation: transform.rotation,
  });
}

/** Set the document output frame (crop / canvas bounds) in source-image
 * coordinates. The frame may extend beyond the source image (expand canvas). */
export async function setFrame(frame: FrameValues): Promise<void> {
  await sendMutation({
    type: "set_frame",
    x: frame.x,
    y: frame.y,
    width: frame.width,
    height: frame.height,
  });
}

export async function setArtboardBackground(
  color: ArtboardBackgroundColor | null,
): Promise<void> {
  await sendMutation({
    type: "set_artboard_background",
    color,
  });
}

/** Register a font blob with the LayerStack and return its `font_id`.
 *  Idempotent on family/name — uploaded families are derived from filenames,
 *  and Rust derives the deterministic id from that name. The wrapper recovers
 *  the canonical id from the registry via `list_fonts` rather than threading
 *  the `AddFont` return value through the mutation dispatcher. */
export async function addFont(family: string, bytes: Uint8Array): Promise<number> {
  await sendMutation({
    type: "add_font",
    family,
    bytes: Array.from(bytes),
  });
  const fonts = await sendRead<FontInfo[]>({ type: "list_fonts" }, "fonts");
  const match = fonts.find((f) => f.family === family);
  if (!match) {
    throw new Error("add_font: registered font not found in list_fonts");
  }
  return match.font_id;
}

export async function listFonts(): Promise<FontInfo[]> {
  return sendRead<FontInfo[]>({ type: "list_fonts" }, "fonts");
}

/** Drop fonts that no text layer references. The dispatched mutation
 *  discards Rust's removed-count return; callers that need it can diff
 *  `listFonts` before/after. */
export async function pruneUnusedFonts(): Promise<void> {
  await sendMutation({ type: "prune_unused_fonts" });
}

export async function applyGradientMask(params: GradientMaskParams): Promise<void> {
  await sendMutation({ type: "apply_gradient_mask", ...params });
  return;
}

export async function removeMask(idx: number): Promise<void> {
  await sendMutation({ type: "remove_mask", layer_idx: idx });
  return;
}

export async function setMaskInverted(
  idx: number,
  inverted: boolean,
): Promise<void> {
  await sendMutation({ type: "set_mask_inverted", layer_idx: idx, inverted });
  return;
}

export async function createBrushMask(layerIdx: number): Promise<void> {
  await sendMutation({ type: "create_brush_mask", layer_idx: layerIdx });
  return;
}

export async function stampBrushMask(
  layerIdx: number,
  cx: number,
  cy: number,
  radius: number,
  softness: number,
  erase: boolean,
): Promise<void> {
  await sendMutation({
    type: "stamp_brush_mask",
    layer_idx: layerIdx,
    cx,
    cy,
    radius,
    softness,
    erase,
  });
  return;
}

export async function endBrushStroke(): Promise<void> {
  await sendMutation({ type: "end_brush_stroke" });
}
// ── Collections ──────────────────────────────────────────────────────────────

export function listCollections(libraryId: string): Promise<Collection[]> {
  return sendRead<Collection[]>(
    { type: "list_collections", library_id: libraryId },
    "collections",
  );
}

export async function createCollection(
  libraryId: string,
  name: string,
): Promise<Collection> {
  // The freshly-minted record lands via the `collection_created` channel
  // notification; correlate by library_id + name (the UI never fires
  // concurrent creates with the same name in the same library).
  return new Promise<Collection>((resolve, reject) => {
    let settled = false;
    const unsub = onChannelMessage("collection_created", (msg) => {
      if (settled) return;
      const collection = msg.collection as Collection | undefined;
      if (
        !collection ||
        collection.library_id !== libraryId ||
        collection.name !== name
      ) {
        return;
      }
      settled = true;
      unsub();
      resolve(collection);
    });
    sendMutation({ type: "create_collection", library_id: libraryId, name }).catch(
      (err) => {
        if (settled) return;
        settled = true;
        unsub();
        reject(err);
      },
    );
  });
}

export async function renameCollection(
  collectionId: string,
  name: string,
): Promise<void> {
  await sendMutation({
    type: "rename_collection",
    collection_id: collectionId,
    name,
  });
}

export async function deleteCollection(collectionId: string): Promise<void> {
  await sendMutation({ type: "delete_collection", collection_id: collectionId });
}

export async function reorderCollection(
  collectionId: string,
  newPosition: number,
): Promise<void> {
  await sendMutation({
    type: "reorder_collection",
    collection_id: collectionId,
    new_position: newPosition,
  });
}

export function listCollectionItems(collectionId: string): Promise<CollectionItem[]> {
  return sendRead<CollectionItem[]>(
    { type: "list_collection_items", collection_id: collectionId },
    "collection_items",
  );
}

export async function addToCollection(
  collectionId: string,
  fingerprints: string[],
): Promise<void> {
  await sendMutation({
    type: "add_to_collection",
    collection_id: collectionId,
    fingerprints,
  });
}

export async function removeFromCollection(
  collectionId: string,
  fingerprints: string[],
): Promise<void> {
  await sendMutation({
    type: "remove_from_collection",
    collection_id: collectionId,
    fingerprints,
  });
}
