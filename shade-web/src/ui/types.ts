export type FileSystemPermissionMode = "read" | "readwrite";
export type FileSystemPermissionState = "granted" | "denied" | "prompt";

export interface BrowserFileSystemHandle {
  kind: "file" | "directory";
  name: string;
  queryPermission(descriptor?: {
    mode?: FileSystemPermissionMode;
  }): Promise<FileSystemPermissionState>;
  requestPermission(descriptor?: {
    mode?: FileSystemPermissionMode;
  }): Promise<FileSystemPermissionState>;
  isSameEntry(other: BrowserFileSystemHandle): Promise<boolean>;
}

export interface BrowserFileHandle extends BrowserFileSystemHandle {
  kind: "file";
  getFile(): Promise<File>;
}

export interface BrowserDirectoryHandle extends BrowserFileSystemHandle {
  kind: "directory";
  values(): AsyncIterable<BrowserFileHandle | BrowserDirectoryHandle>;
}

export interface StackInfo {
  layers: LayerInfo[];
  canvas_width: number;
  canvas_height: number;
  frame?: FrameValues | null;
  generation: number;
}

export interface OpenImageInfo {
  layer_count: number;
  canvas_width: number;
  canvas_height: number;
  source_bit_depth: string;
  fingerprint: string | null;
}

export interface LibraryImageMetadata {
  has_snapshots: boolean;
  latest_snapshot_id: string | null;
  latest_snapshot_created_at?: number | null;
  rating: number | null;
  tags: string[];
}

export interface LibraryImage {
  path: string;
  name: string;
  modified_at: number | null;
  fingerprint: string | null;
  metadata: LibraryImageMetadata;
}

export interface LibraryImageListing {
  items: LibraryImage[];
  is_complete: boolean;
}

export interface ToneValues {
  exposure: number;
  contrast: number;
  blacks: number;
  whites: number;
  highlights: number;
  shadows: number;
  gamma: number;
}

export interface ColorValues {
  saturation: number;
  vibrancy: number;
  temperature: number;
  tint: number;
  lift: ColorWheelValues;
  gamma: ColorWheelValues;
  gain: ColorWheelValues;
}

/** One tonal zone's color wheel (shade-lib `ColorWheel`). */
export interface ColorWheelValues {
  /** Puck in vectorscope coordinates (x = +Cb, y = -Cr), unit disk. */
  x: number;
  y: number;
  exposure: number;
  saturation: number;
}

export interface HslValues {
  red_hue: number;
  red_sat: number;
  red_lum: number;
  green_hue: number;
  green_sat: number;
  green_lum: number;
  blue_hue: number;
  blue_sat: number;
  blue_lum: number;
}

export interface CurveControlPoint {
  x: number;
  y: number;
}

export interface AdjustmentValues {
  tone: ToneValues | null;
  curves: CurveValues | null;
  ls_curve: CurveValues | null;
  color: ColorValues | null;
  vignette: { amount: number } | null;
  sharpen: { amount: number } | null;
  grain: { amount: number; size: number } | null;
  glow: { amount: number } | null;
  hsl: HslValues | null;
  denoise: { luma_strength: number; chroma_strength: number; mode: number } | null;
}

/** A curve through control points; no points is the identity curve. */
export interface CurveValues {
  control_points: CurveControlPoint[];
}

export interface MaskParamsInfo {
  kind: "linear" | "radial" | "brush" | "subject";
  x1?: number | null;
  y1?: number | null;
  x2?: number | null;
  y2?: number | null;
  cx?: number | null;
  cy?: number | null;
  radius?: number | null;
}

/** shade-app `LayerKind`. */
export type LayerKind = "image" | "adjustment" | "text" | "group";

/** shade-lib `BlendMode`. */
export type BlendMode =
  | "Normal"
  | "Multiply"
  | "Screen"
  | "Overlay"
  | "SoftLight"
  | "Luminosity";

/** shade-app `AdjustmentKind`: the adjustment an edit sets. */
export type AdjustmentKind =
  | "tone"
  | "color"
  | "curves"
  | "ls_curve"
  | "vignette"
  | "sharpen"
  | "grain"
  | "glow"
  | "hsl"
  | "denoise";

/** shade-app `NewLayerKind`: the op a new adjustment layer starts with. */
export type NewLayerKind = "adjustment" | "curves" | "ls_curve";

/** shade-lib `LayerId`: stable across edits and saving, unlike the index.
 * Branded, so an index cannot be passed where an id is meant. */
export type LayerId = number & { readonly __layerId: unique symbol };

export interface LayerInfo {
  id: LayerId;
  kind: LayerKind;
  name?: string | null;
  visible: boolean;
  /** Member of the nearest group header above it. */
  grouped: boolean;
  /** Group headers only: folded in the layers panel. */
  collapsed: boolean;
  opacity: number;
  blend_mode?: BlendMode;
  has_mask?: boolean;
  mask_inverted?: boolean;
  mask_params?: MaskParamsInfo | null;
  adjustments?: AdjustmentValues | null;
  transform?: ImageTransformValues | null;
  text?: TextLayerValues | null;
}

/** Affine transform applied to an image layer. Shares the shape of
 * {@link TextTransformValues}; named distinctly to document intent. */
export interface ImageTransformValues {
  tx: number;
  ty: number;
  scale_x: number;
  scale_y: number;
  rotation: number;
}

/** The document output frame (crop / canvas bounds) in source-image pixel
 * coordinates. May extend beyond the source image (negative origin or
 * dimensions exceeding the canvas) to expand the canvas with transparent
 * margins. Axis-aligned — no rotation. */
export interface FrameValues {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type ArtboardBackgroundColor = [number, number, number, number];

export type TextAlignName = "left" | "center" | "right" | "justify";
export type TextAnchorName =
  | "top-left"
  | "top-center"
  | "top-right"
  | "center-left"
  | "center"
  | "center-right"
  | "bottom-left"
  | "bottom-center"
  | "bottom-right"
  | "baseline-left"
  | "baseline-center"
  | "baseline-right";

export interface TextStyleValues {
  /** Font ID into the LayerStack font registry (decoded `u64` as JS number). */
  font_id: number;
  size_px: number;
  line_height: number;
  letter_spacing: number;
  /** `null` disables wrapping. */
  max_width: number | null;
  align: TextAlignName;
  anchor: TextAnchorName;
  /** OpenType weight (100..=900). */
  weight: number;
  italic: boolean;
  /** Linear sRGB straight alpha - `[r, g, b, a]`. */
  color: [number, number, number, number];
}

export interface TextTransformValues {
  tx: number;
  ty: number;
  scale_x: number;
  scale_y: number;
  rotation: number;
}

export interface TextLayerValues {
  content: string;
  style: TextStyleValues;
  transform: TextTransformValues;
  /** Layout-derived AABB in canvas pixels (translation applied). `null` when
   *  the layer is empty or no font is registered. */
  bounds?: TextBoundsValues | null;
}

export interface TextBoundsValues {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface FontInfo {
  font_id: number;
  family: string;
  /** Decimal-encoded `u64` content hash (FNV-1a over the blob). */
  blob_hash: string;
  /** True for the single preferred default font (Noto Sans KR), used to seed
   * new text layers. */
  is_default: boolean;
  /** True for bundled system fonts (Inter + Noto). Grouped under "System" in
   * the picker, distinct from user uploads. */
  is_system: boolean;
}

/** Partial style update - undefined fields leave the corresponding style
 * field unchanged. To clear `max_width`, set it to `null` explicitly. */
export interface TextStylePatch {
  font_id?: number;
  size_px?: number;
  line_height?: number;
  letter_spacing?: number;
  max_width?: number | null;
  align?: TextAlignName;
  anchor?: TextAnchorName;
  weight?: number;
  italic?: boolean;
  color?: [number, number, number, number];
}

export interface PreviewFrame {
  pixels: Uint8Array;
  width: number;
  height: number;
}

export interface PreviewCrop {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface PreviewRequest {
  target_width: number;
  target_height: number;
  crop?: PreviewCrop;
  /** Render the full source image ignoring the document frame. */
  ignore_frame?: boolean;
}

export interface MediaLibrary {
  id: string;
  name: string;
}

export interface BrowserPresetLayer {
  kind: "adjustment";
  name: string | null;
  visible: boolean;
  opacity: number;
  adjustments: AdjustmentValues | null;
  mask_params: MaskParamsInfo | null;
}

export type BrowserStackLayer = Record<string, unknown>;

/** Persisted edits of one image (shade-app `PersistedLayerData`). */
export interface BrowserEditVersion {
  layers: BrowserStackLayer[];
  mask_params?: Record<string, unknown>;
  fonts?: Record<string, unknown>;
  frame?: unknown | null;
  background_color?: ArtboardBackgroundColor | null;
  image_transform?: unknown | null;
}

/** shade-app `PresetFile`. */
export interface BrowserPresetFile extends BrowserEditVersion {
  version: number;
}

export interface BrowserMediaPlatform {
  pickDirectory(): Promise<BrowserDirectoryHandle | null>;
  listMediaLibraries(): Promise<MediaLibrary[]>;
  listLibraryImages(libraryId: string): Promise<LibraryImageListing>;
  addMediaLibrary(handle: BrowserDirectoryHandle): Promise<MediaLibrary>;
  removeMediaLibrary(id: string): Promise<void>;
  prepareImageOpen(path: string): Promise<void>;
  getImageSource(path: string): Promise<{ bytes: ArrayBuffer; fileName: string | null }>;
  getImageFileSource(
    file: Blob,
    fileName: string,
  ): Promise<{ bytes: ArrayBuffer; fileName: string | null }>;
}

export interface BrowserPresetsPlatform {
  listPresets(): Promise<PresetInfo[]>;
  savePreset(name: string, file: BrowserPresetFile): Promise<PresetInfo>;
  renamePreset(oldName: string, newName: string): Promise<PresetInfo>;
  deletePreset(name: string): Promise<void>;
  loadPreset(name: string): Promise<BrowserPresetFile>;
}

export interface BrowserSnapshotRecord {
  id: string;
  fingerprint: string | null;
  display_index: number;
  created_at: number;
  is_current: boolean;
  layers: BrowserStackLayer[] | BrowserPresetLayer[];
  mask_params?: Record<string, unknown>;
  fonts?: Record<string, unknown>;
  frame?: unknown | null;
  background_color?: ArtboardBackgroundColor | null;
  image_transform?: unknown | null;
}

export type BrowserSnapshotData =
  | { id: string; file: BrowserPresetFile }
  | { id: string; layers: BrowserPresetLayer[] };

export interface BrowserSnapshotsPlatform {
  listSnapshots(fingerprint: string | null): Promise<SnapshotInfo[]>;
  getLatestSnapshotInfoMap(
    fingerprints: string[],
  ): Promise<Map<string, { id: string; created_at: number }>>;
  getSnapshot(id: string): Promise<BrowserSnapshotRecord>;
  getCurrentSnapshot(fingerprint: string | null): Promise<BrowserSnapshotData | null>;
  getLatestSnapshot(fingerprint: string | null): Promise<BrowserSnapshotData | null>;
  saveSnapshot(
    file: BrowserEditVersion,
    fingerprint: string | null,
  ): Promise<EditSnapshotInfo>;
  persistCurrentSnapshot(
    file: BrowserEditVersion,
    fingerprint: string | null,
  ): Promise<EditSnapshotInfo>;
  markSnapshotCurrent(id: string): Promise<void>;
}

export interface PresetInfo {
  name: string;
  created_at: number;
  source?: "user" | "bundled";
  read_only?: boolean;
}

export interface EditSnapshotInfo {
  id: string;
}

export interface SnapshotInfo {
  id: string;
  display_index: number;
  created_at: number;
  is_current: boolean;
  peer_origin: string | null;
}

export interface MediaRatingParams {
  fingerprint: string;
  rating: number | null;
}

export interface LinearGradientMask {
  kind: "linear";
  layer: LayerId;
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

export interface RadialGradientMask {
  kind: "radial";
  layer: LayerId;
  cx: number;
  cy: number;
  radius: number;
}

export type GradientMaskParams = LinearGradientMask | RadialGradientMask;

export interface Collection {
  id: string;
  library_id: string;
  name: string;
  position: number;
  created_at: number;
  item_count: number;
}

export interface CollectionItem {
  fingerprint: string;
  position: number;
  added_at: number;
}

export type ChannelMessage =
  | { type: "collection_changed"; collection_id: string }
  | { type: "preset_list_changed" }
  | { type: "fonts_changed" }
  | { type: "layer_stack_snapshot"; stack: unknown }
  | { type: "media_metadata_changed"; fingerprints: string[] }
  | { type: "collection_list_changed" }
  | { type: "collection_created"; collection: unknown }
  | { type: "snapshot_saved"; fingerprint: string | null; id: string }
  | {
      type: "read_response";
      read_id: number;
      kind: string;
      value: unknown;
      done: boolean;
    }
  | { type: "read_failed"; read_id: number; message: string };

export type ApplyEditPayload = Record<string, unknown>;
export type ApplyGradientMaskPayload = Record<string, unknown>;
export type StampBrushMaskPayload = Record<string, unknown>;

/** Pure document mutations, applied by the shared Rust editor core
 * (shade-wasm `Mutation`), which also records the undo history. */
export type EditorMutationRequest =
  | { type: "add_layer"; kind: NewLayerKind }
  | { type: "delete_layer"; layer: LayerId }
  /** `to` is a position: the layer lands before the layer now at index `to`. */
  | { type: "move_layer"; layer: LayerId; to: number }
  | { type: "group_layer"; layer: LayerId }
  | { type: "ungroup"; group: LayerId }
  | { type: "set_group_collapsed"; group: LayerId; collapsed: boolean }
  | { type: "set_layer_visible"; layer: LayerId; visible: boolean }
  | { type: "set_layer_opacity"; layer: LayerId; opacity: number }
  | { type: "rename_layer"; layer: LayerId; name: string | null }
  | { type: "replace_stack"; layers_json: string }
  | ({ type: "apply_edit" } & ApplyEditPayload)
  | ({ type: "apply_gradient_mask" } & ApplyGradientMaskPayload)
  | { type: "remove_mask"; layer: LayerId }
  | { type: "set_mask_inverted"; layer: LayerId; inverted: boolean }
  | { type: "create_brush_mask"; layer: LayerId }
  | ({ type: "stamp_brush_mask" } & StampBrushMaskPayload)
  | { type: "add_text_layer"; content: string; font_id: number; size_px: number }
  | { type: "update_text_content"; layer: LayerId; content: string }
  | ({ type: "update_text_style" } & Record<string, unknown>)
  | {
      type: "set_text_transform";
      layer: LayerId;
      tx: number;
      ty: number;
      scale_x: number;
      scale_y: number;
      rotation: number;
    }
  | {
      type: "set_image_transform";
      layer: LayerId;
      tx: number;
      ty: number;
      scale_x: number;
      scale_y: number;
      rotation: number;
    }
  | { type: "set_frame"; x: number; y: number; width: number; height: number }
  | { type: "set_artboard_background"; color: ArtboardBackgroundColor | null }
  | { type: "add_font"; family: string; bytes: number[] }
  | { type: "prune_unused_fonts" }
  | { type: "undo" }
  | { type: "redo" }
  | { type: "reset_history" };

export type MutationRequest =
  | EditorMutationRequest
  | { type: "load_snapshot"; id: string }
  | { type: "load_preset"; name: string }
  | { type: "apply_preset_snapshot"; name: string }
  | { type: "set_media_rating"; fingerprint: string; rating: number | null }
  | { type: "set_media_tags"; fingerprint: string; tags: string[] }
  | { type: "save_preset"; name: string }
  | { type: "save_preset_from_json"; name: string; json: string }
  | { type: "rename_preset"; old_name: string; new_name: string }
  | { type: "delete_preset"; name: string }
  | { type: "create_collection"; library_id: string; name: string }
  | { type: "rename_collection"; collection_id: string; name: string }
  | { type: "delete_collection"; collection_id: string }
  | { type: "reorder_collection"; collection_id: string; new_position: number }
  | { type: "add_to_collection"; collection_id: string; fingerprints: string[] }
  | {
      type: "remove_from_collection";
      collection_id: string;
      fingerprints: string[];
    }
  | { type: "save_snapshot" }
  /** Persist the document after the brush stroke's stamps. */
  | { type: "end_brush_stroke" };

export type ReadRequest =
  | { type: "list_media_ratings"; fingerprints: string[] }
  | { type: "list_presets" }
  | { type: "list_snapshots" }
  | { type: "list_collections"; library_id: string }
  | { type: "list_collection_items"; collection_id: string }
  | { type: "get_preset_json"; name: string }
  | { type: "get_snapshot_preset_json"; fingerprint: string }
  | { type: "list_fonts" };

export interface Transport {
  /** Send a fire-and-forget mutation. Results flow back via `onMessage`. */
  sendMutation(request: MutationRequest): Promise<void>;
  /** Send a read request. Results flow back via `onMessage` as ReadResponse. */
  sendRead(readId: number, request: ReadRequest): Promise<void>;
  /** Subscribe to incoming ChannelMessages. Returns an unsubscribe fn. */
  onMessage(handler: (msg: ChannelMessage) => void): () => void;
}

export interface HostHooks {
  // ── DOM-gated host APIs ─────────────────────────────────────────────
  pickDirectory(): Promise<BrowserDirectoryHandle | null>;
  pickExportTarget(): Promise<string | null>;

  // ── Media libraries ─────────────────────────────────────────────────
  // Browser directory handles cannot be sent through the worker transport,
  // so the host implements library management on the main thread.
  listMediaLibraries(): Promise<MediaLibrary[]>;
  addMediaLibrary(handle: BrowserDirectoryHandle): Promise<MediaLibrary>;
  removeMediaLibrary(id: string): Promise<void>;

  // ── Library listing cache ───────────────────────────────────────────
  getCachedLocalLibraryItems(libraryId: string): Promise<LibraryImage[]>;
  loadLocalLibraryItemsCachedOrRemote(libraryId: string): Promise<LibraryImageListing>;

  // ── Thumbnail-src resolution ────────────────────────────────────────
  resolveLocalThumbnailSrc(
    path: string,
    latestSnapshotId: string | null,
    signal: AbortSignal,
  ): Promise<string>;
  resetLocalThumbnailFailure(path: string): void;

  // ── Image lifecycle (open/export/preview) ───────────────────────────
  openImage(path: string): Promise<OpenImageInfo>;
  openImageFile(file: File): Promise<OpenImageInfo>;
  prepareImageOpen(path: string): Promise<void>;
  exportImage(path: string): Promise<void>;
  renderPreview(request?: PreviewRequest): Promise<PreviewFrame>;
  getLayerStack(): Promise<StackInfo>;
  restoreCurrentBrowserSnapshot(fingerprint: string): Promise<boolean>;
}
