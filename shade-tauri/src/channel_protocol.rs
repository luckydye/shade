//! Coordination channel protocol — metadata-only messages between Rust and JS.
//!
//! Carries invalidation/progress/lightweight metadata (Rust → JS) and the
//! read/mutation requests (JS → Rust). Never carries pixel buffers — those go
//! through the dedicated preview channel or the `shade://` custom protocol.

use serde::Serialize;

/// Everything pushed over the coordination channel: core events plus the
/// responses to `dispatch_read`. Both halves are `type`-tagged.
#[derive(Serialize, Debug)]
#[serde(untagged)]
pub enum ChannelMessage {
    App(shade_app::AppEvent),
    Read(ReadMessage),
}

#[derive(Serialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReadMessage {
    // Response to a `ReadRequest` dispatched through `dispatch_read`. The
    // `read_id` correlates with the originating request; `kind` discriminates
    // the payload shape and `value` carries the typed result as JSON.
    //
    // Single-shot reads emit one message with `done: true`. Streaming reads
    // emit multiple messages with the same `read_id`; the final message
    // carries `done: true`. Frontends discriminate via the `sendRead` vs
    // `sendChunkedRead` helpers.
    ReadResponse {
        read_id: u32,
        kind: String,
        value: serde_json::Value,
        done: bool,
    },
    // Error variant for failed reads — same correlation key.
    ReadFailed {
        read_id: u32,
        message: String,
    },
}

/// Editor-state mutation requests (JS → Rust). Sent through the single
/// `dispatch_mutation` invoke endpoint. Each variant carries the same payload
/// the original granular invoke command used; results land via channel
/// notifications (`LayerStackSnapshot` for stack-shape changes; future
/// `SnapshotSaved` / `PeerMetadataApplied` for the ones that returned ids).
///
/// The shape is transport-agnostic so a future web-worker backend can accept
/// the same tagged messages over `postMessage`.
#[derive(serde::Deserialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MutationRequest {
    AddLayer {
        kind: String,
    },
    DeleteLayer {
        idx: usize,
    },
    MoveLayer {
        from: usize,
        to: usize,
    },
    SetLayerVisible {
        idx: usize,
        visible: bool,
    },
    SetLayerOpacity {
        idx: usize,
        opacity: f32,
    },
    RenameLayer {
        idx: usize,
        name: Option<String>,
    },
    ReplaceStack {
        layers_json: String,
    },
    ApplyEdit(serde_json::Value),
    ApplyGradientMask(serde_json::Value),
    RemoveMask {
        idx: usize,
    },
    CreateBrushMask {
        idx: usize,
    },
    StampBrushMask(serde_json::Value),
    LoadSnapshot {
        id: String,
    },
    LoadPreset {
        name: String,
    },
    ApplyPresetSnapshot {
        name: String,
    },

    // Text layers & fonts. `AddTextLayer`/`AddFont` return values
    // (`layer_idx` / `font_id`) are discarded by the dispatcher: text layers
    // are always appended (caller derives idx from the next `LayerStackSnapshot`),
    // and font ids are recovered via the `ListFonts` read by family/name.
    AddTextLayer {
        content: String,
        font_id: u64,
        size_px: f32,
    },
    UpdateTextContent {
        layer_idx: usize,
        content: String,
    },
    UpdateTextStyle(serde_json::Value),
    SetTextTransform {
        layer_idx: usize,
        tx: f32,
        ty: f32,
        scale_x: f32,
        scale_y: f32,
        rotation: f32,
    },
    SetImageTransform {
        layer_idx: usize,
        tx: f32,
        ty: f32,
        scale_x: f32,
        scale_y: f32,
        rotation: f32,
    },
    SetFrame {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    SetArtboardBackground {
        color: Option<[f32; 4]>,
    },
    AddFont {
        family: String,
        bytes: Vec<u8>,
    },
    PruneUnusedFonts,

    // Media metadata
    SetMediaRating {
        fingerprint: String,
        rating: Option<u8>,
    },
    SetMediaTags {
        fingerprint: String,
        tags: Vec<String>,
    },
    ApplyPeerMetadata {
        peer_endpoint_id: String,
        fingerprints: Vec<String>,
    },

    // Presets
    SavePreset {
        name: String,
    },
    SavePresetFromJson {
        name: String,
        json: String,
    },
    RenamePreset {
        old_name: String,
        new_name: String,
    },
    DeletePreset {
        name: String,
    },

    // Collections (the new Collection record from `CreateCollection` lands
    // via the `CollectionCreated` notification; the bridge wrapper correlates
    // by library_id + name).
    CreateCollection {
        library_id: String,
        name: String,
    },
    RenameCollection {
        collection_id: String,
        name: String,
    },
    DeleteCollection {
        collection_id: String,
    },
    ReorderCollection {
        collection_id: String,
        new_position: i64,
    },
    AddToCollection {
        collection_id: String,
        fingerprints: Vec<String>,
    },
    RemoveFromCollection {
        collection_id: String,
        fingerprints: Vec<String>,
    },

    // Snapshots
    SaveSnapshot,

    // Batch operations (long-running; final count returns via
    // `BatchCompleted`, per-item progress for export rides
    // `BatchExportProgress`).
    BatchApplyPresetSnapshot {
        items: serde_json::Value,
        name: String,
    },
    BatchClearEdits {
        paths: Vec<String>,
    },
    BatchExportImages {
        items: serde_json::Value,
        target_dir: String,
    },

    // Library additions / S3 updates land via the MediaLibraryUpserted
    // notification; bridge wrappers one-shot subscribe for the next message.
    AddMediaLibrary {
        path: String,
    },
    AddS3MediaLibrary {
        params: serde_json::Value,
    },
    UpdateS3MediaLibrary {
        library_id: String,
        params: serde_json::Value,
    },

    // Library config (add_media_library, add_s3_media_library,
    // update_s3_media_library return rich Library records and stay as
    // regular invokes — same exception as create_collection).
    SetMediaLibraryOrder {
        library_order: Vec<String>,
    },
    SetLibraryMode {
        library_id: String,
        mode: String,
        #[serde(default)]
        sync_target: Option<String>,
    },
    RefreshLibraryIndex {
        library_id: String,
    },
    DeleteMediaLibraryItem {
        path: String,
    },
    RemoveMediaLibrary {
        id: String,
    },
    UploadMediaLibraryUrl {
        library_id: String,
        url: String,
        file_name: String,
    },
    UploadMediaLibraryFile {
        library_id: String,
        file_name: String,
        bytes: Vec<u8>,
        #[serde(default)]
        modified_at: Option<u64>,
        #[serde(default)]
        append_timestamp_on_conflict: bool,
    },
    UploadMediaLibraryPath {
        library_id: String,
        path: String,
    },
    CopyMediaToLibrary {
        target_library_id: String,
        source_path: String,
        file_name: String,
    },

    // Peer
    PairPeerDevice {
        peer_endpoint_id: String,
    },
    SetLocalAwareness {
        #[serde(default)]
        display_name: Option<String>,
        #[serde(default)]
        fingerprint: Option<String>,
        #[serde(default)]
        snapshot_id: Option<String>,
    },
}

/// Read requests (JS → Rust). Sent through `dispatch_read`; results come back
/// over the coordination channel as `ChannelMessage::ReadResponse` keyed by
/// `read_id`. Binary reads (`get_mask_thumbnail`, `get_peer_image_bytes`) and
/// `get_layer_stack` (already pushed reactively via `LayerStackSnapshot`) are
/// intentionally excluded.
#[derive(serde::Deserialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReadRequest {
    ListPictures,
    ListMediaLibraries,
    ListLibraryImages {
        library_id: String,
    },
    ListMediaRatings {
        fingerprints: Vec<String>,
    },
    ListPresets,
    ListSnapshots,
    ListCollections {
        library_id: String,
    },
    ListCollectionItems {
        collection_id: String,
    },
    ListPeerPictures {
        peer_endpoint_id: String,
    },
    GetLocalPeerDiscoverySnapshot,
    GetS3MediaLibrary {
        library_id: String,
    },
    GetPresetJson {
        name: String,
    },
    GetSnapshotPresetJson {
        fingerprint: String,
    },
    GetPeerAwareness {
        peer_endpoint_id: String,
    },
    GetStackSnapshot,
    SyncPeerSnapshots {
        peer_endpoint_id: String,
        fingerprint: String,
    },
    SyncPeerThumbnails {
        peer_endpoint_id: String,
    },
    ListFonts,
}
