//! Media view state and intents on [`Store`]: libraries, the item listing,
//! search, grid layout, selection, collections, batch operations, uploads,
//! peer discovery and the thumbnail scheduler/cache. Nothing in here renders.

use gpui_component::notification::NotificationType;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    ClipboardEntry, ClipboardItem, Context, ImageFormat, Modifiers, PathPromptOptions, RenderImage,
    SharedString, Task,
};
use image::{Frame, RgbaImage};
use shade_app::media::{
    filename_from_url, format_month, media_grid_rows, modification_month,
    normalize_filename_filter, pasted_image_file_name, transform_image_url, MediaGridRow,
    MediaItem, MediaSelection,
};
use shade_app::media_libraries::MediaLibrary;
use shade_app::media_view::local_utc_offset_seconds;
use shade_app::presets::BatchPresetItem;
use shade_app::{App, AppEvent};
use shade_io::p2p::LocalPeer;
use shade_io::{AddS3LibraryParams, Collection};

use crate::canvas::OpenMode;
use crate::store::{Preview, Store};

/// Minimum tile widths per zoom step (`PICTURE_GRID_ZOOM_LEVELS`).
pub const ZOOM_LEVELS: [f32; 7] = [80., 100., 120., 160., 200., 260., 320.];
pub const DEFAULT_ZOOM_INDEX: usize = 3;
pub const GRID_GAP: f32 = 2.;
pub const GRID_PADDING: f32 = 16.;
pub const TILE_LABEL_HEIGHT: f32 = 20.;
pub const MONTH_ROW_HEIGHT: f32 = 40.;
pub const MAX_ACTIVE_THUMBNAIL_LOADS: usize = 6;
/// Decoded thumbnails kept beyond the visible ones.
pub const THUMBNAIL_CACHE_SIZE: usize = 192;
pub const PEER_POLL_INTERVAL: Duration = Duration::from_millis(1500);

pub enum Thumbnail {
    Ready { image: Arc<RenderImage>, used: u64 },
    Failed(SharedString),
}

/// LRU cache of decoded thumbnails keyed by [`MediaItem::thumbnail_id`], fed
/// by a scheduler that loads only what is visible (newest request first) and
/// aborts loads that scrolled out of view.
#[derive(Default)]
pub struct Thumbnails {
    pub entries: HashMap<String, Thumbnail>,
    /// In-flight loads: generation and abort handle.
    pub active: HashMap<String, (u64, tokio::task::AbortHandle)>,
    pub visible: Vec<String>,
    pub tick: u64,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub label: SharedString,
    pub completed: u64,
    pub total: u64,
    /// The file being worked on, when the operation reports one.
    pub current_name: Option<SharedString>,
}

#[derive(Clone)]
pub struct S3Draft {
    /// Library being edited; `None` adds a new one.
    pub library_id: Option<String>,
    pub params: AddS3LibraryParams,
}

/// Value carried while dragging grid tiles (onto collections / libraries / out).
#[derive(Clone)]
pub struct DraggedMedia {
    pub keys: Vec<String>,
}

/// Value carried while reordering collections.
#[derive(Clone)]
pub struct DraggedCollection {
    pub id: String,
    pub name: SharedString,
}

/// An entry of the active library's actions menu (see `Store::library_actions`).
#[derive(Clone, Debug, PartialEq)]
pub enum LibraryAction {
    Refresh,
    EnableSync,
    DisableSync,
    /// Sync this directory library to one of these libraries.
    SyncTo(Vec<SyncTarget>),
    /// Edit the S3 library with this id.
    EditS3(String),
    Remove,
}

impl LibraryAction {
    pub fn label(&self) -> &'static str {
        match self {
            LibraryAction::Refresh => "Refresh",
            LibraryAction::EnableSync => "Enable Sync",
            LibraryAction::DisableSync => "Disable Sync",
            LibraryAction::SyncTo(_) => "Sync to",
            LibraryAction::EditS3(_) => "Edit S3 Library",
            LibraryAction::Remove => "Remove Library",
        }
    }
}

/// Icon of the kind of storage behind `library`.
pub fn library_icon(library: &MediaLibrary) -> gpui_component::IconName {
    use gpui_component::IconName;
    if library.is_s3() {
        IconName::Globe
    } else if library.is_peer() || library.is_camera() {
        IconName::HardDrive
    } else {
        IconName::Folder
    }
}

/// Collection id prefix of the automatic rating filters in the sidebar.
pub const RATING_COLLECTION_PREFIX: &str = "rating:";

/// Collection id of the automatic filter for `rating`; `0` is unrated.
pub fn rating_collection_id(rating: u8) -> String {
    format!("{RATING_COLLECTION_PREFIX}{rating}")
}

/// The rating an automatic collection id filters for, if it is one.
pub fn rating_collection_rating(id: &str) -> Option<u8> {
    id.strip_prefix(RATING_COLLECTION_PREFIX)?
        .parse()
        .ok()
        .filter(|rating| *rating <= 5)
}

/// "just now", "12s ago", "3m ago" or "2h ago".
pub fn synced_ago(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    match seconds {
        0..=9 => "just now".to_string(),
        10..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        _ => format!("{}h ago", seconds / 3600),
    }
}

/// Library state as a status dot color: refreshing, offline or remote.
pub fn library_indicator(library: &MediaLibrary) -> Option<gpui::Hsla> {
    use crate::theme::{c, palette};
    if library.is_refreshing() {
        Some(c(palette::SKY))
    } else if library.is_offline() {
        Some(c(palette::AMBER))
    } else if library.is_peer() || library.is_camera() || library.is_s3() {
        Some(c(palette::EMERALD))
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SyncTarget {
    pub id: String,
    pub name: String,
}

#[derive(Default)]
pub struct MediaState {
    pub listing_complete: bool,
    /// The in-flight listing: its library and abort handle.
    pub listing: Option<(String, tokio::task::AbortHandle)>,
    /// A reload of the listing library was requested while it was in flight.
    pub reload_pending: bool,
    pub filters: Vec<String>,
    /// Indices into `Store::images` after collection + search filtering.
    pub displayed: Vec<usize>,
    pub displayed_keys: Vec<String>,
    pub rows: Vec<MediaGridRow>,
    pub row_labels: HashMap<usize, SharedString>,
    pub columns: usize,
    pub grid_width: f32,
    /// Smallest tile side; the grid fits as many columns as allow it.
    pub min_tile: f32,
    pub utc_offset: i64,
    pub selection: MediaSelection,
    pub collections: Vec<Collection>,
    pub selected_collection: Option<String>,
    pub collection_members: Option<HashSet<String>>,
    pub peers: Vec<LocalPeer>,
    /// Peer discovery cannot listen on IPv4, so most devices are not found.
    /// It recovers by itself once IPv4 multicast works.
    pub ipv4_discovery_missing: bool,
    pub synced_peers: HashSet<String>,
    pub busy: bool,
    pub scan: Option<Progress>,
    pub sync: Option<Progress>,
    /// The library being synced, including the phase before the first file.
    pub sync_library: Option<String>,
    /// Sync failures by library id, cleared by that library's next success.
    pub sync_errors: HashMap<String, String>,
    /// When a library last synced successfully.
    pub last_sync_success: Option<Instant>,
    pub batch: Option<Progress>,
    pub upload: Option<Progress>,
    /// Number of external files hovering the grid.
    pub upload_drag: Option<usize>,
    pub s3_draft: Option<S3Draft>,
    /// The "Add Device" dialog listing discovered peers is open.
    pub device_dialog: bool,
    /// A paired device downloaded a picture less than [`SERVING_PEER_IDLE`]
    /// ago, e.g. while syncing this device's library.
    pub serving_peer: bool,
    /// Clears `serving_peer` once idle; replaced on every download.
    pub serving_peer_idle: Option<Task<()>>,
}

/// How long after a peer's last download it counts as no longer syncing.
pub const SERVING_PEER_IDLE: Duration = Duration::from_secs(60);

impl Store {
    pub fn start_media(&mut self, cx: &mut Context<Self>) {
        self.media.utc_offset = local_utc_offset_seconds();
        self.load_libraries(cx);
        self.poll_peers(cx);
    }

    pub fn handle_media_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        let active = |s: &Self, id: &str| s.active_library.as_deref() == Some(id);
        match event {
            AppEvent::MediaLibrariesChanged
            | AppEvent::MediaLibraryUpserted { .. }
            | AppEvent::PeerPaired { .. }
            | AppEvent::CameraHostsChanged { .. } => self.load_libraries(cx),
            // Scan progress is shown for the active library only.
            AppEvent::LibraryScanProgress {
                library_id,
                scanned,
                total,
            } => {
                if active(self, &library_id) {
                    self.media.scan = Some(Progress {
                        label: "Indexing library".into(),
                        completed: scanned,
                        total,
                        current_name: None,
                    });
                    self.load_images(cx);
                }
            }
            AppEvent::LibraryScanComplete { library_id } => {
                if active(self, &library_id) {
                    self.media.scan = None;
                    self.load_images(cx);
                }
            }
            AppEvent::LibrarySyncStarted { library_id } => {
                self.media.sync_library = Some(library_id);
            }
            AppEvent::LibrarySyncProgress {
                library_id,
                total,
                completed,
                current_name,
            } => {
                let label: SharedString = self
                    .libraries
                    .iter()
                    .find(|library| library.id == library_id)
                    .map_or_else(
                        || SharedString::from("Syncing library"),
                        |library| SharedString::from(format!("Syncing {}", library.name)),
                    );
                self.media.sync = (completed < total).then(|| Progress {
                    label,
                    completed,
                    total,
                    current_name: current_name.map(Into::into),
                });
            }
            AppEvent::LibrarySyncFinished { library_id, error } => {
                if self.media.sync_library.as_deref() == Some(&library_id) {
                    self.media.sync_library = None;
                }
                match error {
                    Some(error) => {
                        // The scheduler retries every 30 s: only tell the user
                        // when this library's failure is new or changed.
                        let is_new =
                            self.media.sync_errors.get(&library_id) != Some(&error);
                        self.media.sync_errors.insert(library_id, error.clone());
                        if is_new {
                            self.notify(
                                NotificationType::Error,
                                format!("Sync failed: {error}"),
                                cx,
                            );
                        }
                    }
                    None => {
                        self.media.sync_errors.remove(&library_id);
                        self.media.last_sync_success = Some(Instant::now());
                    }
                }
            }
            AppEvent::PeerImageServed => {
                self.media.serving_peer = true;
                self.media.serving_peer_idle = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SERVING_PEER_IDLE).await;
                    // The store is gone with the app; nothing to clear then.
                    let _ = this.update(cx, |this, cx| {
                        this.media.serving_peer = false;
                        cx.notify();
                    });
                }));
                cx.notify();
            }
            AppEvent::BatchExportProgress {
                current,
                total,
                name,
                ..
            } => {
                self.media.batch = (current < total).then(|| Progress {
                    label: format!("Exporting {name}").into(),
                    completed: u64::from(current),
                    total: u64::from(total),
                    current_name: None,
                });
            }
            AppEvent::MediaMetadataChanged { .. }
            | AppEvent::SnapshotSaved { .. }
            | AppEvent::PeerEditsSynced { .. } => {
                if self.active_library.is_some() {
                    self.load_images(cx);
                }
            }
            AppEvent::CollectionListChanged | AppEvent::CollectionCreated { .. } => {
                self.load_collections(cx)
            }
            AppEvent::CollectionChanged { collection_id } => {
                self.load_collections(cx);
                if self.media.selected_collection.as_ref() == Some(&collection_id) {
                    self.load_collection_members(cx);
                }
            }
            _ => {}
        }
    }

    // ── Background work ─────────────────────────────────────────────────

    /// Run `job` on the core; report errors as status. `exclusive` jobs are
    /// refused while another exclusive job runs (the Solid `isSubmitting`).
    pub fn media_job<T, Fut>(
        &mut self,
        exclusive: bool,
        job: impl FnOnce(Arc<App>) -> Fut + 'static,
        done: impl FnOnce(&mut Store, T, &mut Context<Store>) + 'static,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        Fut: Future<Output = shade_app::Result<T>> + Send + 'static,
    {
        if exclusive {
            if self.media.busy {
                self.notify(
                    NotificationType::Warning,
                    "A media library operation is already in progress",
                    cx,
                );
                return;
            }
            self.media.busy = true;
        }
        let result = self.core.spawn(job);
        cx.spawn(async move |this, cx| {
            let result = result.await;
            this.update(cx, |s, cx| {
                if exclusive {
                    s.media.busy = false;
                }
                match result {
                    Ok(value) => done(s, value, cx),
                    Err(error) => s.set_status(error.to_string(), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn poll_peers(&mut self, cx: &mut Context<Self>) {
        let core = self.core.clone();
        cx.spawn(async move |this, cx| loop {
            let snapshot = core
                .spawn(|app| async move { app.get_local_peer_discovery_snapshot().await })
                .await;
            let Ok(snapshot) = snapshot else {
                // Peer-to-peer is not running in this session.
                return;
            };
            let alive = this.update(cx, |s, cx| {
                let online = |peers: &[LocalPeer]| {
                    peers
                        .iter()
                        .map(|peer| peer.endpoint_id.clone())
                        .collect::<HashSet<_>>()
                };
                let ipv4_missing = !snapshot.ipv4_discovery;
                if s.media.ipv4_discovery_missing != ipv4_missing {
                    s.media.ipv4_discovery_missing = ipv4_missing;
                    cx.notify();
                }
                if online(&s.media.peers) != online(&snapshot.peers) {
                    s.media.peers = snapshot.peers;
                    s.load_libraries(cx);
                    // A peer library lists live while online and from its
                    // remembered listing while offline.
                    if s.active_library.as_deref().is_some_and(|id| id.starts_with("peer:")) {
                        s.load_images(cx);
                    }
                    cx.notify();
                }
            });
            if alive.is_err() {
                return;
            }
            cx.background_executor().timer(PEER_POLL_INTERVAL).await;
        })
        .detach();
    }

    // ── Libraries ────────────────────────────────────────────────────────

    pub fn load_libraries(&mut self, cx: &mut Context<Self>) {
        self.media_job(
            false,
            |app| async move { app.list_media_libraries().await },
            |s, libraries, cx| {
                s.libraries = libraries;
                let active_exists = s
                    .active_library
                    .as_ref()
                    .is_some_and(|id| s.libraries.iter().any(|l| &l.id == id));
                if !active_exists {
                    // The library open at the last quit, else the first local one.
                    let saved = s
                        .session
                        .active_library
                        .clone()
                        .filter(|id| s.libraries.iter().any(|l| &l.id == id));
                    if let Some(id) = saved {
                        s.select_library(id, cx);
                        return;
                    }
                    match s.libraries.iter().find(|l| !l.is_peer()) {
                        Some(first) => s.select_library(first.id.clone(), cx),
                        None => s.active_library = None,
                    }
                }
            },
            cx,
        );
    }

    /// What the active library's actions menu offers, each with whether it is
    /// available now; empty while busy or without an active library.
    pub fn library_actions(&self) -> Vec<(LibraryAction, bool)> {
        let Some(library) = self.active_library_entry().filter(|_| !self.media.busy)
        else {
            return Vec::new();
        };
        let mut actions = vec![(LibraryAction::Refresh, library.can_refresh())];
        let targets: Vec<SyncTarget> = self
            .libraries
            .iter()
            .filter(|l| l.id != library.id && (l.is_s3() || l.is_peer()))
            .map(|l| SyncTarget {
                id: l.id.clone(),
                name: l.name.clone(),
            })
            .collect();
        if library.mode == "sync" {
            actions.push((LibraryAction::DisableSync, true));
        } else if library.is_s3() || library.is_peer() {
            actions.push((LibraryAction::EnableSync, true));
        } else if library.kind == "directory" && !targets.is_empty() {
            actions.push((LibraryAction::SyncTo(targets), true));
        }
        if library.is_s3() {
            actions.push((LibraryAction::EditS3(library.id.clone()), true));
        }
        actions.push((LibraryAction::Remove, library.removable));
        actions
    }

    /// Run `action` (for [`LibraryAction::SyncTo`], `sync_target` is the chosen
    /// target's id).
    pub fn run_library_action(
        &mut self,
        action: &LibraryAction,
        sync_target: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match action {
            LibraryAction::Refresh => self.refresh_active_library(cx),
            LibraryAction::EnableSync => self.set_library_mode("sync", None, cx),
            LibraryAction::DisableSync => self.set_library_mode("browse", None, cx),
            LibraryAction::SyncTo(_) => {
                let target = sync_target.expect("syncing needs a chosen target");
                self.set_library_mode("sync", Some(target), cx)
            }
            LibraryAction::EditS3(id) => self.open_s3_form(Some(id.clone()), cx),
            LibraryAction::Remove => self.remove_active_library(cx),
        }
    }

    pub fn active_library_entry(&self) -> Option<&MediaLibrary> {
        let id = self.active_library.as_ref()?;
        self.libraries.iter().find(|library| &library.id == id)
    }

    /// The display name of library `id`, or the id itself.
    pub fn library_name(&self, id: &str) -> String {
        self.libraries
            .iter()
            .find(|library| library.id == id)
            .map_or_else(|| id.to_string(), |library| library.name.clone())
    }

    /// Item counts for the automatic rating filters, `0` being unrated.
    pub fn rating_counts(&self) -> [usize; 6] {
        let mut counts = [0; 6];
        for item in &self.images {
            match item.rating {
                Some(rating @ 1..=5) => counts[rating as usize] += 1,
                _ => counts[0] += 1,
            }
        }
        counts
    }

    /// Whether a real (user-made) collection is selected, rather than a
    /// built-in rating filter.
    pub fn user_collection_selected(&self) -> bool {
        self.media
            .selected_collection
            .as_deref()
            .is_some_and(|id| rating_collection_rating(id).is_none())
    }

    /// The sync failure to show, preferring the active library's.
    pub fn sync_failure(&self) -> Option<(&String, &String)> {
        self.active_library
            .as_deref()
            .and_then(|id| self.media.sync_errors.get_key_value(id))
            .or_else(|| self.media.sync_errors.iter().next())
    }

    /// The sync state shown in a status line: a failure, the running sync, or
    /// when the last sync succeeded. The second value marks a failure.
    pub fn sync_status(&self) -> Option<(SharedString, bool)> {
        // The current attempt wins over an error from the previous one; a
        // failure is shown between attempts, not while retrying.
        if self.media.sync.is_some() || self.media.sync_library.is_some() {
            return Some((SharedString::from("Syncing…"), false));
        }
        if !self.media.sync_errors.is_empty() {
            return Some((SharedString::from("Sync failed"), true));
        }
        let last = self.media.last_sync_success?;
        Some((
            SharedString::from(format!("Synced {}", synced_ago(last.elapsed()))),
            false,
        ))
    }

    pub fn can_write_active_library(&self) -> bool {
        self.active_library_entry()
            .is_some_and(MediaLibrary::is_writable)
    }

    /// Discovered peers that are not added as libraries yet.
    pub fn suggested_peers(&self) -> Vec<&LocalPeer> {
        self.media
            .peers
            .iter()
            .filter(|peer| {
                !self
                    .libraries
                    .iter()
                    .any(|l| l.peer_id() == Some(&peer.endpoint_id))
            })
            .collect()
    }

    pub fn select_library(&mut self, library_id: String, cx: &mut Context<Self>) {
        if self.active_library.as_ref() == Some(&library_id) {
            return;
        }
        if let Some(peer_id) = library_id.strip_prefix("peer:") {
            if self.media.synced_peers.insert(peer_id.to_owned()) {
                let peer_id = peer_id.to_owned();
                self.media_job(
                    false,
                    move |app| async move { app.sync_peer_thumbnails(&peer_id).await },
                    // The sync records the pictures' fingerprints, which key their ratings.
                    |s, _, cx| s.load_images(cx),
                    cx,
                );
            }
        }
        self.tile_size_index = self
            .session
            .library_zoom
            .get(&library_id)
            .copied()
            .unwrap_or(DEFAULT_ZOOM_INDEX);
        self.active_library = Some(library_id);
        self.save_session(cx);
        self.images.clear();
        self.media.scan = None;
        self.media.listing_complete = false;
        self.media.selection = MediaSelection::default();
        self.media.selected_collection = None;
        self.media.collection_members = None;
        self.refresh_display();
        self.load_images(cx);
        self.load_collections(cx);
        cx.notify();
    }

    /// Previous (`-1`) / next (`1`) library, wrapping around.
    pub fn step_library(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.libraries.len();
        if count == 0 {
            return;
        }
        let current = self
            .active_library
            .as_ref()
            .and_then(|id| self.libraries.iter().position(|l| &l.id == id));
        let next = match current {
            Some(index) => (index as isize + delta).rem_euclid(count as isize) as usize,
            None => 0,
        };
        self.select_library(self.libraries[next].id.clone(), cx);
    }

    pub fn add_directory_library(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add Library".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Some(mut paths)) = paths.await.expect("path prompt was dropped")
            else {
                return;
            };
            let path = paths.remove(0).to_string_lossy().into_owned();
            this.update(cx, |s, cx| {
                s.media_job(
                    true,
                    move |app| async move { app.add_media_library(&path).await },
                    |s, library, cx| s.select_library(library.id, cx),
                    cx,
                )
            })
            .ok();
        })
        .detach();
    }

    pub fn open_s3_form(&mut self, library_id: Option<String>, cx: &mut Context<Self>) {
        let Some(id) = library_id else {
            self.media.s3_draft = Some(S3Draft {
                library_id: None,
                params: AddS3LibraryParams {
                    name: None,
                    endpoint: String::new(),
                    bucket: String::new(),
                    region: "us-east-1".into(),
                    access_key_id: String::new(),
                    secret_access_key: String::new(),
                    prefix: None,
                },
            });
            cx.notify();
            return;
        };
        let params = self.core.app.get_s3_media_library(&id);
        match params {
            Ok(params) => {
                self.media.s3_draft = Some(S3Draft {
                    library_id: Some(id),
                    params,
                });
                cx.notify();
            }
            Err(error) => self.set_status(error.to_string(), cx),
        }
    }

    pub fn submit_s3_form(&mut self, params: AddS3LibraryParams, cx: &mut Context<Self>) {
        let draft = self.media.s3_draft.take().expect("S3 form is not open");
        self.media_job(
            true,
            move |app| async move {
                match draft.library_id {
                    Some(id) => app.update_s3_media_library(&id, params).await,
                    None => app.add_s3_media_library(params).await,
                }
            },
            |s, library, cx| s.select_library(library.id, cx),
            cx,
        );
    }

    pub fn close_s3_form(&mut self, cx: &mut Context<Self>) {
        self.media.s3_draft = None;
        cx.notify();
    }

    pub fn open_device_dialog(&mut self, cx: &mut Context<Self>) {
        self.media.device_dialog = true;
        cx.notify();
    }

    pub fn close_device_dialog(&mut self, cx: &mut Context<Self>) {
        self.media.device_dialog = false;
        cx.notify();
    }

    pub fn pair_peer(&mut self, peer_id: String, cx: &mut Context<Self>) {
        let library_id = format!("peer:{peer_id}");
        self.media_job(
            true,
            move |app| async move { app.pair_peer_device(peer_id).await },
            move |s, (), cx| {
                s.media.device_dialog = false;
                s.load_libraries(cx);
                s.select_library(library_id, cx);
            },
            cx,
        );
    }

    pub fn remove_active_library(&mut self, cx: &mut Context<Self>) {
        let library = self.active_library_entry().expect("no active library");
        assert!(library.removable, "library is not removable");
        let id = library.id.clone();
        self.media_job(
            true,
            move |app| async move { app.remove_media_library(&id).await },
            |_, (), _| {},
            cx,
        );
    }

    pub fn refresh_active_library(&mut self, cx: &mut Context<Self>) {
        let id = self.active_library.clone().expect("no active library");
        self.refresh_library(id, cx);
    }

    /// Rescan library `id` from disk, then reload the shown images.
    pub fn refresh_library(&mut self, id: String, cx: &mut Context<Self>) {
        self.media_job(
            true,
            move |app| async move { app.refresh_library_index(&id).await },
            |s, (), cx| s.load_images(cx),
            cx,
        );
    }

    pub fn set_library_mode(
        &mut self,
        mode: &'static str,
        target: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let id = self.active_library.clone().expect("no active library");
        self.media_job(
            false,
            move |app| async move { app.set_library_mode(id, mode, target) },
            |_, (), _| {},
            cx,
        );
    }

    // ── Items ────────────────────────────────────────────────────────────

    pub fn load_images(&mut self, cx: &mut Context<Self>) {
        let library_id = self.active_library.clone().expect("no active library");
        if let Some((loading, abort)) = &self.media.listing {
            if *loading == library_id {
                self.media.reload_pending = true;
                return;
            }
            // A listing of the previous library would block until it finishes or times out.
            abort.abort();
        }
        self.media.reload_pending = false;
        let app = self.core.app.clone();
        let task = self.core.runtime.spawn({
            let library_id = library_id.clone();
            async move { app.list_media_items(&library_id).await }
        });
        let task_id = task.id();
        self.media.listing = Some((library_id, task.abort_handle()));
        cx.spawn(async move |this, cx| {
            let listed = match task.await {
                Ok(listed) => listed,
                Err(error) if error.is_cancelled() => return,
                Err(error) => panic!("listing task panicked: {error}"),
            };
            this.update(cx, |s, cx| {
                // Superseded by a listing of another library.
                if s.media.listing.as_ref().map(|(_, abort)| abort.id()) != Some(task_id) {
                    return;
                }
                s.media.listing = None;
                match listed {
                    Ok(listing) => {
                        s.images = listing.items;
                        s.media.listing_complete = listing.is_complete;
                        s.refresh_display();
                        // Thumbnail ids (snapshot suffixes) are known now.
                        s.pump_thumbnails(cx);
                    }
                    Err(error) => s.set_status(error.to_string(), cx),
                }
                if s.media.reload_pending {
                    s.load_images(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Recompute the displayed items and grid rows after the listing,
    /// collection, search, zoom or grid width changed.
    pub fn refresh_display(&mut self) {
        let members = self.media.collection_members.as_ref();
        let filters = &self.media.filters;
        let rating = self
            .media
            .selected_collection
            .as_deref()
            .and_then(rating_collection_rating);
        self.media.displayed = self
            .images
            .iter()
            .enumerate()
            .filter(|(_, item)| match rating {
                Some(0) => item.rating.is_none(),
                Some(rating) => item.rating == Some(rating),
                None => members.is_none_or(|members| {
                    item.collection_fingerprint()
                        .is_some_and(|fp| members.contains(fp))
                }),
            })
            .filter(|(_, item)| item.matches_filters(filters))
            .map(|(index, _)| index)
            .collect();
        self.media.displayed_keys = self
            .media
            .displayed
            .iter()
            .map(|&i| self.images[i].key.clone())
            .collect();
        self.media
            .selection
            .retain_available(&self.media.displayed_keys);
        let min_tile = self.media.min_tile;
        self.media.columns =
            (((self.media.grid_width + GRID_GAP) / (min_tile + GRID_GAP)).floor()
                as usize)
                .max(1);
        let offset = self.media.utc_offset;
        let months: Vec<_> = self
            .media
            .displayed
            .iter()
            .map(|&i| modification_month(self.images[i].modified_at, offset))
            .collect();
        self.media.rows = media_grid_rows(&months, self.media.columns);
        self.media.row_labels = self
            .media
            .rows
            .iter()
            .enumerate()
            .filter_map(|(row, kind)| match kind {
                MediaGridRow::Month(month) => Some((row, format_month(*month).into())),
                MediaGridRow::Items(_) => None,
            })
            .collect();
    }

    pub fn tile_width(&self) -> f32 {
        let columns = self.media.columns as f32;
        if self.media.grid_width <= 0. {
            return self.media.min_tile;
        }
        (self.media.grid_width - GRID_GAP * (columns - 1.)) / columns
    }

    pub fn row_height(&self, row: usize) -> f32 {
        match self.media.rows[row] {
            MediaGridRow::Month(_) => MONTH_ROW_HEIGHT,
            MediaGridRow::Items(_) => self.tile_width() + TILE_LABEL_HEIGHT,
        }
    }

    /// Record the grid's content width and smallest tile side (called after
    /// layout); re-flows the rows when either changed.
    pub fn set_grid_size(&mut self, width: f32, min_tile: f32, cx: &mut Context<Self>) {
        if (self.media.grid_width - width).abs() < 0.5 && self.media.min_tile == min_tile
        {
            return;
        }
        self.media.grid_width = width;
        self.media.min_tile = min_tile;
        self.refresh_display();
        cx.notify();
    }

    pub fn set_filter(&mut self, value: &str, cx: &mut Context<Self>) {
        let filters = normalize_filename_filter(value);
        if filters != self.media.filters {
            self.media.filters = filters;
            self.refresh_display();
            cx.notify();
        }
    }

    pub fn zoom_library(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.tile_size_index = self
            .tile_size_index
            .saturating_add_signed(delta)
            .min(ZOOM_LEVELS.len() - 1);
        if let Some(id) = self.active_library.clone() {
            self.session.library_zoom.insert(id, self.tile_size_index);
            let session = self.session.clone();
            if let Err(error) = crate::session::save(&self.session_path, &session) {
                self.set_status(error.to_string(), cx);
            }
        }
        // The grid re-flows when the view reports the new tile size.
        cx.notify();
    }

    pub fn item_by_key(&self, key: &str) -> Option<&MediaItem> {
        self.images.iter().find(|item| item.key == key)
    }

    pub fn selected_items(&self) -> Vec<&MediaItem> {
        self.media
            .selection
            .selected
            .iter()
            .map(|key| self.item_by_key(key).expect("selected item is listed"))
            .collect()
    }

    /// Rating shared by the rateable selected items; `None` when they differ
    /// or none is rated.
    pub fn selection_rating(&self) -> Option<u8> {
        let mut ratings = self
            .selected_items()
            .into_iter()
            .filter(|item| item.collection_fingerprint().is_some())
            .map(|item| item.rating);
        let first = ratings.next().flatten()?;
        ratings.all(|rating| rating == Some(first)).then_some(first)
    }

    /// Rate every rateable selected item; `None` clears the rating.
    pub fn set_selection_rating(&mut self, rating: Option<u8>, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.media.selection.selected.iter().cloned().collect();
        self.set_rating(&keys, rating, cx);
    }

    /// Rate the rateable items among `keys`; `None` clears the rating.
    pub fn set_rating(
        &mut self,
        keys: &[String],
        rating: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<String> = keys
            .iter()
            .map(|key| self.item_by_key(key).expect("rated item is listed"))
            .filter_map(|item| item.collection_fingerprint().map(str::to_owned))
            .collect();
        if ids.is_empty() {
            return;
        }
        self.media_job(
            false,
            move |app| async move {
                for id in ids {
                    app.set_media_rating(id, rating).await?;
                }
                Ok(())
            },
            |_, (), _| {},
            cx,
        );
    }

    /// Tile click: shift extends, cmd/ctrl toggles, plain click opens.
    pub fn click_item(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        self.media.selection.focused = Some(key.to_owned());
        if modifiers.shift {
            let keys = self.media.displayed_keys.clone();
            self.media.selection.select_range(key, &keys);
        } else if modifiers.secondary(cx) {
            self.media.selection.toggle(key);
        } else {
            self.media.selection.clear();
            let thumbnail = self
                .item_by_key(key)
                .expect("clicked item is listed")
                .thumbnail_id();
            if matches!(
                self.thumbnails.entries.get(&thumbnail),
                Some(Thumbnail::Failed(_))
            ) {
                self.thumbnails.entries.remove(&thumbnail);
            }
            let index = self
                .images
                .iter()
                .position(|item| item.key == key)
                .expect("listed");
            self.open_item(index, cx);
        }
        cx.notify();
    }

    /// Tile right click: selects only `key` unless it is already selected,
    /// so a multi-selection survives right-clicking one of its items.
    pub fn right_click_item(&mut self, key: &str, cx: &mut Context<Self>) {
        let selection = &mut self.media.selection;
        selection.focused = Some(key.to_owned());
        if !selection.contains(key) {
            selection.clear();
            selection.toggle(key);
        }
        cx.notify();
    }

    pub fn toggle_selection(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) {
        if shift {
            let keys = self.media.displayed_keys.clone();
            self.media.selection.select_range(key, &keys);
        } else {
            self.media.selection.toggle(key);
        }
        cx.notify();
    }

    /// Decoded library thumbnail of media locator `path`, if loaded.
    pub fn thumbnail_of(&self, path: &str) -> Option<Arc<RenderImage>> {
        match self.thumbnails.entries.get(&self.thumbnail_id_of(path))? {
            Thumbnail::Ready { image, .. } => Some(image.clone()),
            Thumbnail::Failed(_) => None,
        }
    }

    /// Thumbnail cache id of media locator `path`: the listed item's id, else
    /// the locator itself (the loader takes any media path).
    pub fn thumbnail_id_of(&self, path: &str) -> String {
        self.images
            .iter()
            .find(|item| item.path == path)
            .map_or_else(|| path.to_owned(), MediaItem::thumbnail_id)
    }

    /// Show the library thumbnail on every artboard without a backdrop: an
    /// artboard renders its backdrop only while it is selected, so the others
    /// would stay blank until first selected.
    pub fn fill_artboard_backdrops(&mut self) {
        let missing: Vec<(u64, String)> = self
            .canvas
            .artboards
            .iter()
            .filter(|artboard| artboard.backdrop.is_none())
            .map(|artboard| (artboard.id, artboard.path.clone()))
            .collect();
        for (id, path) in missing {
            let Some(image) = self.thumbnail_of(&path) else {
                continue;
            };
            let artboard = self
                .canvas
                .artboards
                .iter_mut()
                .find(|artboard| artboard.id == id)
                .expect("artboard listed above");
            // The whole image: the artboard clips it to its (maybe cropped) frame.
            artboard.backdrop = Some(Preview {
                image,
                region: shade_lib::crop::full_canvas_frame(
                    artboard.width,
                    artboard.height,
                ),
                generation: 0,
            });
        }
    }

    /// Ids the thumbnail cache should hold: the visible grid / strip items and
    /// the artboards still showing their thumbnail.
    pub fn wanted_thumbnail_ids(&self) -> Vec<String> {
        let mut ids = self.thumbnails.visible.clone();
        ids.extend(
            self.canvas
                .artboards
                .iter()
                .filter(|artboard| artboard.backdrop.is_none())
                .map(|artboard| self.thumbnail_id_of(&artboard.path)),
        );
        ids
    }

    pub fn open_item(&mut self, index: usize, cx: &mut Context<Self>) {
        self.open_paths(vec![self.images[index].path.clone()], cx);
    }

    /// How media dropped at window position `at` opens: centered there when
    /// artboards are shown, else as the first ones.
    pub fn drop_mode(&self, at: gpui::Point<gpui::Pixels>) -> OpenMode {
        match self.overlay_view() {
            Some(view) => OpenMode::Drop(
                view.transform
                    .screen_to_world(self.local(crate::canvas::point(at))),
            ),
            None => OpenMode::Append,
        }
    }

    /// Open the items `keys` dropped at window position `at`.
    pub fn drop_media(
        &mut self,
        keys: &[String],
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mode = self.drop_mode(at);
        let opens = keys
            .iter()
            .map(|key| {
                (
                    self.item_by_key(key)
                        .expect("dragged item is listed")
                        .path
                        .clone(),
                    mode,
                )
            })
            .collect();
        self.canvas.drop_preview = None;
        self.open_media(opens, cx);
    }

    /// Open every selected item as side-by-side artboards, in selection order.
    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        let paths = self
            .selected_items()
            .into_iter()
            .map(|item| item.path.clone())
            .collect();
        self.media.selection.clear();
        self.open_paths(paths, cx);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let keys = self.media.displayed_keys.clone();
        self.media.selection.select_all(&keys);
        cx.notify();
    }

    pub fn toggle_focused(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.media.selection.focused.clone() {
            self.media.selection.toggle(&key);
            cx.notify();
        }
    }

    /// Escape in the media view: closes the device dialog, else clears the selection.
    pub fn cancel_selection(&mut self, cx: &mut Context<Self>) {
        if self.media.device_dialog {
            self.close_device_dialog(cx);
            return;
        }
        self.media.selection.clear();
        cx.notify();
    }

    /// Arrow keys: `columns` steps for up/down.
    pub fn move_focus(&mut self, delta: isize, vertical: bool, cx: &mut Context<Self>) {
        let step = if vertical {
            delta * self.media.columns as isize
        } else {
            delta
        };
        let keys = self.media.displayed_keys.clone();
        self.media.selection.move_focus(&keys, step);
        cx.notify();
    }

    /// Enter: open the selection, or else the focused item.
    pub fn open_focused(&mut self, cx: &mut Context<Self>) {
        if !self.media.selection.selected.is_empty() {
            self.open_selected(cx);
            return;
        }
        let Some(key) = self.media.selection.focused.clone() else {
            return;
        };
        self.click_item(&key, Modifiers::default(), cx);
    }

    /// Row of the grid holding `key` (to scroll it into view).
    pub fn row_of(&self, key: &str) -> Option<usize> {
        let position = self.media.displayed_keys.iter().position(|k| k == key)?;
        self.media.rows.iter().position(|row| match row {
            MediaGridRow::Items(range) => range.contains(&position),
            MediaGridRow::Month(_) => false,
        })
    }

    // ── Batch operations (SelectionBar) ──────────────────────────────────

    pub fn apply_preset_to_selected(&mut self, name: String, cx: &mut Context<Self>) {
        let items: Vec<MediaItem> = self.selected_items().into_iter().cloned().collect();
        let count = items.len();
        self.notify(
            NotificationType::Info,
            format!("Applying {name} to {count} image{}…", plural(count)),
            cx,
        );
        let batch: Vec<BatchPresetItem> = items
            .into_iter()
            .map(|item| BatchPresetItem {
                path: item.path,
                fingerprint: item.fingerprint,
            })
            .collect();
        let preset = name.clone();
        self.media_job(
            true,
            move |app| async move { app.batch_apply_preset_snapshot(batch, &preset).await },
            move |s, count, cx| {
                s.notify(NotificationType::Success, format!("Applied {name} and saved {count} snapshot{}", plural(count as usize)), cx);
                s.load_images(cx);
            },
            cx,
        );
    }

    pub fn clear_edits_of_selected(&mut self, cx: &mut Context<Self>) {
        // Edits are stored locally by source name, peer pictures included.
        let paths: Vec<String> = self
            .selected_items()
            .into_iter()
            .map(|item| item.source_name().to_owned())
            .collect();
        self.media_job(
            true,
            move |app| async move { app.batch_clear_edits(paths).await },
            |s, count, cx| {
                s.notify(
                    NotificationType::Success,
                    format!("Cleared edits for {count} image{}", plural(count as usize)),
                    cx,
                );
                s.load_images(cx);
            },
            cx,
        );
    }

    pub fn export_selected(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.media.selection.selected.iter().cloned().collect();
        let target = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Some(mut dirs)) = target.await.expect("path prompt was dropped")
            else {
                return;
            };
            let dir = dirs.remove(0).to_string_lossy().into_owned();
            this.update(cx, |s, cx| {
                s.export_items(
                    &keys,
                    dir.clone(),
                    move |s, paths, cx| {
                        let count = paths.len();
                        s.notify(
                            NotificationType::Success,
                            format!("Exported {count} image{} to {dir}", plural(count)),
                            cx,
                        )
                    },
                    cx,
                )
            })
            .ok();
        })
        .detach();
    }

    /// Export the items `keys`, edits applied, into directory `dir`, then
    /// hand the written files to `done`.
    pub fn export_items(
        &mut self,
        keys: &[String],
        dir: String,
        done: impl FnOnce(&mut Store, Vec<PathBuf>, &mut Context<Store>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let batch: Vec<_> = keys
            .iter()
            .map(|key| self.item_by_key(key).expect("exported item is listed"))
            .map(|item| shade_app::batch::BatchExportItem {
                path: item.path.clone(),
                fingerprint: item.fingerprint.clone(),
                name: item.name.clone(),
            })
            .collect();
        self.media_job(
            true,
            move |app| async move {
                std::fs::create_dir_all(&dir).map_err(shade_app::Error::from)?;
                app.batch_export_images(batch, &dir).await
            },
            move |s, paths, cx| {
                s.media.batch = None;
                done(s, paths, cx)
            },
            cx,
        )
    }

    pub fn delete_selected(&mut self, cx: &mut Context<Self>) {
        // Peer libraries are never writable, so peer pictures never get here.
        assert!(
            self.can_write_active_library(),
            "selected library is readonly"
        );
        let items: Vec<MediaItem> = self.selected_items().into_iter().cloned().collect();
        self.media_job(
            true,
            move |app| async move {
                for item in items {
                    app.delete_media_library_item(&item.path).await?;
                }
                Ok(())
            },
            |s, (), cx| {
                s.media.selection.clear();
                s.load_images(cx);
            },
            cx,
        );
    }

    /// Copy items into another writable library (tile drop on a tab, or the
    /// selection bar).
    pub fn copy_to_library(
        &mut self,
        library_id: String,
        keys: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .libraries
            .iter()
            .find(|l| l.id == library_id)
            .expect("copy target library is listed");
        assert!(target.is_writable(), "copy target library is readonly");
        let refresh = target.is_s3();
        let items: Vec<(String, String)> = keys
            .iter()
            .map(|key| self.item_by_key(key).expect("copied item is listed"))
            .filter(|item| item.peer.is_none())
            .map(|item| (item.path.clone(), item.name.clone()))
            .collect();
        let count = items.len();
        self.media_job(
            true,
            move |app| async move {
                for (path, name) in items {
                    app.copy_media_to_library(&library_id, &path, &name).await?;
                }
                if refresh {
                    app.refresh_library_index(&library_id).await?;
                }
                Ok(())
            },
            move |s, (), cx| {
                s.notify(
                    NotificationType::Success,
                    format!("Copied {count} image{}", plural(count)),
                    cx,
                )
            },
            cx,
        );
    }

    // ── Collections ──────────────────────────────────────────────────────

    pub fn load_collections(&mut self, cx: &mut Context<Self>) {
        let Some(library_id) = self.active_library.clone() else {
            return;
        };
        self.media_job(
            false,
            {
                let library_id = library_id.clone();
                move |app| async move { app.list_collections(&library_id).await }
            },
            move |s, collections, _| {
                if s.active_library.as_ref() == Some(&library_id) {
                    s.media.collections = collections;
                }
            },
            cx,
        );
    }

    pub fn select_collection(
        &mut self,
        collection_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.media.selected_collection = collection_id;
        self.media.collection_members = None;
        self.refresh_display();
        // Rating filters read the item ratings directly; only real
        // collections need their members loaded.
        if self.user_collection_selected() {
            self.load_collection_members(cx);
        }
        cx.notify();
    }

    pub fn load_collection_members(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.media.selected_collection.clone() else {
            return;
        };
        if rating_collection_rating(&id).is_some() {
            return;
        }
        self.media_job(
            false,
            {
                let id = id.clone();
                move |app| async move { app.collection_fingerprints(&id).await }
            },
            move |s, members, _| {
                if s.media.selected_collection.as_ref() == Some(&id) {
                    s.media.collection_members = Some(members);
                    s.refresh_display();
                }
            },
            cx,
        );
    }

    pub fn fingerprints_of(&self, keys: &[String]) -> Vec<String> {
        keys.iter()
            .filter_map(|key| {
                self.item_by_key(key)?
                    .collection_fingerprint()
                    .map(str::to_owned)
            })
            .collect()
    }

    /// Create an "Untitled" collection, select it and add `keys` to it.
    pub fn create_collection(&mut self, keys: Vec<String>, cx: &mut Context<Self>) {
        let library_id = self.active_library.clone().expect("no active library");
        let fingerprints = self.fingerprints_of(&keys);
        self.media_job(
            false,
            move |app| async move {
                let collection = app.create_collection(&library_id, "Untitled").await?;
                if !fingerprints.is_empty() {
                    app.add_to_collection(collection.id.clone(), fingerprints)
                        .await?;
                }
                Ok(collection.id)
            },
            |s, id, cx| s.select_collection(Some(id), cx),
            cx,
        );
    }

    pub fn add_to_collection(
        &mut self,
        collection_id: String,
        keys: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let fingerprints = self.fingerprints_of(&keys);
        if fingerprints.is_empty() {
            return;
        }
        self.media_job(
            false,
            move |app| async move { app.add_to_collection(collection_id, fingerprints).await },
            |_, (), _| {},
            cx,
        );
    }

    pub fn remove_selected_from_collection(&mut self, cx: &mut Context<Self>) {
        let collection_id = self
            .media
            .selected_collection
            .clone()
            .expect("no collection selected");
        let fingerprints = self.fingerprints_of(&self.media.selection.selected.clone());
        self.media.selection.clear();
        self.media_job(
            false,
            move |app| async move {
                app.remove_from_collection(collection_id, fingerprints)
                    .await
            },
            |_, (), _| {},
            cx,
        );
    }

    pub fn rename_collection(
        &mut self,
        id: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.media_job(
            false,
            move |app| async move { app.rename_collection(id, &name).await },
            |_, (), _| {},
            cx,
        );
    }

    pub fn delete_collection(&mut self, id: String, cx: &mut Context<Self>) {
        if self.media.selected_collection.as_ref() == Some(&id) {
            self.select_collection(None, cx);
        }
        self.media_job(
            false,
            move |app| async move { app.delete_collection(&id).await },
            |_, (), _| {},
            cx,
        );
    }

    /// Drop collection `id` onto the collection at `onto`.
    pub fn move_collection(&mut self, id: String, onto: usize, cx: &mut Context<Self>) {
        let position = self.media.collections[onto].position;
        self.media_job(
            false,
            move |app| async move { app.reorder_collection(&id, position).await },
            |_, (), _| {},
            cx,
        );
    }

    // ── Uploads ──────────────────────────────────────────────────────────

    /// Files dropped at window position `at` onto the viewport: image files
    /// dropped onto the open document become image layers of it; anything
    /// else is uploaded and opened where it was dropped.
    pub fn drop_files(
        &mut self,
        paths: Vec<PathBuf>,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let only_files = paths.iter().all(|path| {
            path.is_file() && shortcut_link(&path.to_string_lossy()).is_none()
        });
        if only_files && self.over_open_document(at) {
            self.media.upload_drag = None;
            self.add_image_layer_paths(paths, cx);
            return;
        }
        let mode = self.drop_mode(at);
        self.upload_paths(paths, Some(mode), cx);
    }

    /// Whether window position `at` is over the open document's artboard.
    pub fn over_open_document(&self, at: gpui::Point<gpui::Pixels>) -> bool {
        let (Some(view), Some(artboard)) = (self.overlay_view(), self.selected_artboard())
        else {
            return false;
        };
        if self.document.is_none() {
            return false;
        }
        let world = view
            .transform
            .screen_to_world(self.local(crate::canvas::point(at)));
        let bounds = artboard.to_world(crate::canvas_math::types::Rect {
            x: 0.0,
            y: 0.0,
            width: artboard.width,
            height: artboard.height,
        });
        crate::canvas::contains(bounds, world)
    }

    /// Upload dropped files and folders (folders contribute their images,
    /// Internet Shortcuts the image they link to); with `open` the uploads
    /// are then added to the canvas that way.
    pub fn upload_paths(
        &mut self,
        paths: Vec<PathBuf>,
        open: Option<OpenMode>,
        cx: &mut Context<Self>,
    ) {
        self.media.upload_drag = None;
        if !self.can_write_active_library() {
            self.notify(
                NotificationType::Warning,
                "The selected library is readonly",
                cx,
            );
            return;
        }
        let library = self
            .active_library_entry()
            .expect("writable implies active");
        let (library_id, refresh) = (library.id.clone(), library.is_s3());
        self.media.upload = Some(Progress {
            label: "Uploading".into(),
            completed: 0,
            total: paths.len() as u64,
            current_name: None,
        });
        self.media_job(
            true,
            move |app| async move {
                let mut files = Vec::new();
                for path in paths {
                    if path.is_dir() {
                        let images =
                            shade_app::media_libraries::collect_images_in_directory(
                                &path,
                            )?;
                        files.extend(images.into_iter().map(|image| image.path));
                    } else {
                        files.push(path.to_string_lossy().into_owned());
                    }
                }
                let mut uploaded = Vec::new();
                for file in &files {
                    uploaded.push(match shortcut_link(file) {
                        Some(link) => {
                            let link = link?;
                            let url = transform_image_url(&link)
                                .ok_or_else(|| format!("Not an image link: {link}"))?;
                            let name = filename_from_url(&link, unix_now_ms())?;
                            app.upload_media_library_url(&library_id, &url, &name).await?
                        }
                        None => app.upload_media_library_path(&library_id, file).await?,
                    });
                }
                if refresh {
                    app.refresh_library_index(&library_id).await?;
                }
                Ok(uploaded)
            },
            move |s, uploaded, cx| {
                s.media.upload = None;
                let count = uploaded.len();
                s.notify(
                    NotificationType::Success,
                    format!("Uploaded {count} file{}", plural(count)),
                    cx,
                );
                s.uploaded(uploaded, open, cx);
            },
            cx,
        );
    }

    /// Reload the listing after an upload; with `open` also add the
    /// uploaded media to the canvas that way.
    pub fn uploaded(&mut self, paths: Vec<String>, open: Option<OpenMode>, cx: &mut Context<Self>) {
        self.load_images(cx);
        if let Some(mode) = open.filter(|_| !paths.is_empty()) {
            let opens = paths.into_iter().map(|path| (path, mode)).collect();
            self.open_media(opens, cx);
        }
    }

    /// Paste images, file paths or an image URL into the active library;
    /// with `open` the uploads are then added to the canvas. Returns false
    /// when the clipboard holds no media.
    pub fn paste_media(&mut self, open: Option<OpenMode>, cx: &mut Context<Self>) -> bool {
        let Some(media) = cx.read_from_clipboard().and_then(|item| pasted_media(&item))
        else {
            return false;
        };
        if !self.can_write_active_library() {
            self.notify(
                NotificationType::Warning,
                "The selected library is readonly",
                cx,
            );
            return true;
        }
        let library_id = self
            .active_library
            .clone()
            .expect("writable implies active");
        let refresh = self.active_library_entry().is_some_and(MediaLibrary::is_s3);
        let images = match media {
            Ok(PastedMedia::Paths(paths)) => {
                self.upload_paths(paths, open, cx);
                return true;
            }
            Ok(PastedMedia::Images(images)) => images,
            Ok(PastedMedia::Url { url, name }) => {
                self.media_job(
                    true,
                    move |app| async move {
                        let path = app.upload_media_library_url(&library_id, &url, &name).await?;
                        if refresh {
                            app.refresh_library_index(&library_id).await?;
                        }
                        Ok(vec![path])
                    },
                    move |s, paths, cx| s.uploaded(paths, open, cx),
                    cx,
                );
                return true;
            }
            Err(error) => {
                self.set_status(error.to_string(), cx);
                return true;
            }
        };
        self.media_job(
            true,
            move |app| async move {
                let mut paths = Vec::new();
                for (name, bytes) in images {
                    paths.push(
                        app.upload_media_library_file(&library_id, &name, bytes, None, true)
                            .await?,
                    );
                }
                if refresh {
                    app.refresh_library_index(&library_id).await?;
                }
                Ok(paths)
            },
            move |s, paths, cx| s.uploaded(paths, open, cx),
            cx,
        );
        true
    }

    pub fn set_upload_drag(&mut self, count: Option<usize>, cx: &mut Context<Self>) {
        let count = count.filter(|_| self.can_write_active_library());
        if self.media.upload_drag != count {
            self.media.upload_drag = count;
            cx.notify();
        }
    }

    // ── Thumbnails ───────────────────────────────────────────────────────

    /// The grid reports which thumbnails it shows (in display order); loads
    /// start for missing ones and loads for hidden ones are aborted.
    pub fn set_visible_thumbnails(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let thumbnails = &mut self.thumbnails;
        if thumbnails.visible == ids {
            return;
        }
        thumbnails.tick += 1;
        let tick = thumbnails.tick;
        for id in &ids {
            if let Some(Thumbnail::Ready { used, .. }) = thumbnails.entries.get_mut(id) {
                *used = tick;
            }
        }
        thumbnails.visible = ids;
        let wanted = self.wanted_thumbnail_ids();
        self.thumbnails.active.retain(|id, (_, handle)| {
            let keep = wanted.contains(id);
            if !keep {
                handle.abort();
            }
            keep
        });
        self.pump_thumbnails(cx);
    }

    pub fn pump_thumbnails(&mut self, cx: &mut Context<Self>) {
        self.fill_artboard_backdrops();
        let wanted = self.wanted_thumbnail_ids();
        while self.thumbnails.active.len() < MAX_ACTIVE_THUMBNAIL_LOADS {
            let next = wanted.iter().find(|id| {
                !self.thumbnails.entries.contains_key(*id)
                    && !self.thumbnails.active.contains_key(*id)
            });
            let Some(id) = next.cloned() else {
                return;
            };
            self.thumbnails.generation += 1;
            let generation = self.thumbnails.generation;
            let app = self.core.app.clone();
            let load_id = id.clone();
            let task = self.core.runtime.spawn(async move {
                let bytes = app.load_thumbnail_bytes(&load_id).await?;
                tokio::task::spawn_blocking(move || decode_thumbnail(&bytes))
                    .await
                    .expect("thumbnail decode panicked")
            });
            self.thumbnails
                .active
                .insert(id.clone(), (generation, task.abort_handle()));
            cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |s, cx| s.finish_thumbnail(id, generation, result, cx))
                    .ok();
            })
            .detach();
        }
    }

    pub fn finish_thumbnail(
        &mut self,
        id: String,
        generation: u64,
        result: Result<shade_app::Result<RenderImage>, tokio::task::JoinError>,
        cx: &mut Context<Self>,
    ) {
        // A newer load of the same id replaced this one, or it was aborted.
        if self.thumbnails.active.get(&id).map(|(g, _)| *g) != Some(generation) {
            return;
        }
        self.thumbnails.active.remove(&id);
        let entry = match result.expect("thumbnail load was aborted but still active") {
            Ok(image) => Thumbnail::Ready {
                image: Arc::new(image),
                used: self.thumbnails.tick,
            },
            Err(error) => Thumbnail::Failed(error.to_string().into()),
        };
        self.thumbnails.entries.insert(id, entry);
        self.evict_thumbnails();
        // A newly decoded thumbnail may stand in for an artboard's backdrop.
        self.pump_thumbnails(cx);
        cx.notify();
    }

    /// Keep at most `THUMBNAIL_CACHE_SIZE` hidden decoded thumbnails; evicted
    /// images leave the sprite atlas via `pending_drops`.
    pub fn evict_thumbnails(&mut self) {
        let thumbnails = &mut self.thumbnails;
        let mut hidden: Vec<(u64, String)> = thumbnails
            .entries
            .iter()
            .filter(|(id, _)| !thumbnails.visible.contains(id))
            .filter_map(|(id, entry)| match entry {
                Thumbnail::Ready { used, .. } => Some((*used, id.clone())),
                Thumbnail::Failed(_) => None,
            })
            .collect();
        if hidden.len() <= THUMBNAIL_CACHE_SIZE {
            return;
        }
        hidden.sort();
        for (_, id) in &hidden[..hidden.len() - THUMBNAIL_CACHE_SIZE] {
            if let Some(Thumbnail::Ready { image, .. }) = thumbnails.entries.remove(id) {
                self.pending_drops.push(image);
            }
        }
    }
}

pub fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// Media found on the clipboard, ready to upload.
pub enum PastedMedia {
    Paths(Vec<PathBuf>),
    /// `(file name, encoded bytes)` per image.
    Images(Vec<(String, Vec<u8>)>),
    Url { url: String, name: String },
}

/// The media on `clipboard`: file paths, images or an image URL. `None`
/// when it holds none (e.g. copied edits), an error for unusable media.
pub fn pasted_media(clipboard: &ClipboardItem) -> Option<shade_app::Result<PastedMedia>> {
    let now_ms = unix_now_ms();
    let mut images = Vec::new();
    for entry in &clipboard.entries {
        match entry {
            ClipboardEntry::ExternalPaths(paths) => {
                return Some(Ok(PastedMedia::Paths(paths.paths().to_vec())));
            }
            ClipboardEntry::Image(image) => {
                let Some(extension) = pasted_image_extension(image.format) else {
                    return Some(Err(format!(
                        "Unsupported pasted image type: {}",
                        image.format.mime_type()
                    ).into()));
                };
                let name = pasted_image_file_name(extension, now_ms, images.len() + 1);
                images.push((name, image.bytes.clone()));
            }
            ClipboardEntry::String(_) => {}
        }
    }
    if !images.is_empty() {
        return Some(Ok(PastedMedia::Images(images)));
    }
    let text = clipboard.text()?;
    let text = text.trim();
    let url = transform_image_url(text)?;
    Some(filename_from_url(text, now_ms).map(|name| PastedMedia::Url { url, name }))
}

pub fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_millis() as u64
}

/// The link in an Internet Shortcut (`.url`) file, the form links dragged
/// out of browsers arrive in; `None` for other files.
pub fn shortcut_link(path: &str) -> Option<Result<String, String>> {
    let is_shortcut = std::path::Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("url"));
    is_shortcut.then(|| {
        std::fs::read_to_string(path)
            .map_err(|error| format!("{path}: {error}"))?
            .lines()
            .find_map(|line| line.strip_prefix("URL="))
            .map(|link| link.trim().to_owned())
            .ok_or_else(|| format!("No link in {path}"))
    })
}

pub fn pasted_image_extension(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("png"),
        ImageFormat::Jpeg => Some("jpg"),
        ImageFormat::Webp => Some("webp"),
        ImageFormat::Tiff => Some("tiff"),
        _ => None,
    }
}

/// Decode encoded thumbnail bytes into a BGRA sprite.
pub fn decode_thumbnail(bytes: &[u8]) -> shade_app::Result<RenderImage> {
    let mut rgba: RgbaImage = image::load_from_memory(bytes)
        .map_err(|error| format!("thumbnail decode failed: {error}"))?
        .to_rgba8();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(RenderImage::new(smallvec::smallvec![Frame::new(rgba)]))
}
