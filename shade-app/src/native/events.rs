//! Core → host notifications. Serializes with `type` tags in snake_case so a
//! JS frontend can consume them directly.

use crate::editor::{LayerInfoResponse, LayerStackInfo};
use crate::native::media_libraries::MediaLibrary;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    LibraryScanProgress {
        library_id: String,
        scanned: u64,
        total: u64,
    },
    LibraryScanComplete {
        library_id: String,
    },
    LibrarySyncProgress {
        library_id: String,
        total: u64,
        completed: u64,
        current_name: Option<String>,
    },
    ImageOpenPhase {
        phase: String,
    },
    /// Aggregate progress for in-flight thumbnail generation (cache misses that
    /// actually decode/fetch). `total` is the size of the current burst since
    /// the queue was last idle; `completed` is `total - pending`. `total == 0`
    /// means idle. `seq` is monotonic so consumers can drop stale messages.
    ThumbnailProgress {
        completed: u64,
        total: u64,
        seq: u64,
    },
    BatchExportProgress {
        current: u32,
        total: u32,
        name: String,
        error: Option<String>,
    },
    /// Final completion of a batch mutation; correlation is by `kind`.
    BatchCompleted {
        kind: String,
        count: u32,
    },
    PeerPaired {
        peer_id: String,
        name: String,
    },
    CollectionChanged {
        collection_id: String,
    },
    PresetListChanged,
    CameraHostsChanged {
        hosts: Vec<String>,
    },
    /// A new document was installed in the editor (followed by its
    /// `LayerStackSnapshot`). Undo history starts fresh.
    ImageOpened {
        info: LayerInfoResponse,
        source_name: Option<String>,
    },
    /// Authoritative layer-stack state, pushed after every editor mutation.
    LayerStackSnapshot {
        stack: LayerStackInfo,
    },
    /// Rating / tags changed for these fingerprints.
    MediaMetadataChanged {
        fingerprints: Vec<String>,
    },
    /// The collection list within a library changed (create/delete/reorder).
    CollectionListChanged,
    CollectionCreated {
        collection: shade_io::Collection,
    },
    SnapshotSaved {
        fingerprint: Option<String>,
        id: String,
    },
    /// The configured media-library list changed (add/remove/reorder/mode).
    MediaLibrariesChanged,
    /// A media library was added or updated.
    MediaLibraryUpserted {
        library: MediaLibrary,
    },
}

/// Which side initiated a peer pairing that the user must confirm.
#[derive(Clone, Debug)]
pub enum PairingRequest {
    /// The local user asked to pair with `peer_endpoint_id`.
    Outbound { peer_endpoint_id: String },
    /// `peer_endpoint_id` wants to browse the local media library.
    Inbound { peer_endpoint_id: String },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PreviewQuality {
    Interactive,
    Final,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PreviewFrameKind {
    Rgba,
    RgbaFloat16,
    /// Display-encoded BGRA8 (straight alpha) from the resident-source
    /// `Renderer::render_preview` path; ready to hand to a native image.
    Bgra8,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PreviewColorSpace {
    Srgb,
    DisplayP3,
}
/// Rectangle in output (preview target) pixels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewPixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PreviewPixelRect {
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: (self.x + self.width).max(other.x + other.width) - x,
            height: (self.y + self.height).max(other.y + other.height) - y,
        }
    }
}

/// A rendered viewport preview, `width`×`height` pixels laid out per `kind`
/// (RGBA8, little-endian RGBA f16 or BGRA8). `crop_*` is the rendered region
/// in source-image coordinates. With `dirty` set, `pixels` hold only that
/// sub-rect of the `width`×`height` output; the host patches it into the
/// frame it shows for the same region.
#[derive(Clone, Debug)]
pub struct PreviewFrame {
    pub artboard_id: String,
    pub generation: u64,
    pub quality: PreviewQuality,
    pub width: u32,
    pub height: u32,
    pub crop_x: f64,
    pub crop_y: f64,
    pub crop_width: f64,
    pub crop_height: f64,
    pub kind: PreviewFrameKind,
    pub color_space: PreviewColorSpace,
    pub dirty: Option<PreviewPixelRect>,
    pub pixels: Vec<u8>,
}

/// Implemented by the host that owns the [`crate::App`].
pub trait AppHost: Send + Sync + 'static {
    /// Deliver a notification. Called from any thread, including plain
    /// worker threads; must not block.
    fn emit(&self, event: AppEvent);
    /// Deliver a rendered preview frame (render worker thread).
    fn preview_frame(&self, frame: PreviewFrame);
    /// Ask the user to confirm a peer pairing. Blocking; always called on a
    /// blocking-capable thread.
    fn confirm_peer_pairing(&self, request: PairingRequest) -> bool;
}
