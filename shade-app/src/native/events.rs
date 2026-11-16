//! Core → host notifications.

use crate::editor::{LayerInfoResponse, LayerStackInfo};
use crate::native::media_libraries::MediaLibrary;

#[derive(Debug)]
pub enum AppEvent {
    LibraryScanProgress {
        library_id: String,
        scanned: u64,
        total: u64,
    },
    LibraryScanComplete {
        library_id: String,
    },
    /// A paired device is downloading one of this device's pictures.
    PeerImageServed,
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
    /// Edit versions of these fingerprints changed by syncing with a peer.
    PeerEditsSynced {
        fingerprints: Vec<String>,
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

#[derive(Clone, Copy, Debug)]
pub enum PreviewQuality {
    Interactive,
    Final,
}
/// Rectangle in output (preview target) pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// A rendered viewport preview: `width`×`height` sRGB display-encoded BGRA8
/// (straight alpha), ready to hand to a native image. `crop_*` is the rendered region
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
