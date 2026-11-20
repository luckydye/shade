use crate::editor::EditorState;
use crate::native::events::{AppEvent, AppHost};
use crate::native::paths::AppPaths;
use crate::native::peers::AppPeerProvider;
use crate::native::render::{
    spawn_render_worker, spawn_thumbnail_render_worker, RenderJob, ThumbnailRenderJob,
};
use crate::native::tagging_worker::{
    spawn_thumbnail_tagging_worker, ThumbnailTaggingService,
};
use crate::native::subject::SubjectService;
use crate::native::thumbnail_progress::ThumbnailProgress;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

pub const SUPERSEDED_IMAGE_LOAD_ERROR: &str = "image load superseded by newer request";

/// The desktop application core. Owned by the host behind an `Arc`.
pub struct App {
    pub host: Arc<dyn AppHost>,
    pub paths: AppPaths,
    pub editor: Mutex<EditorState>,
    pub library_db: Arc<shade_io::LibraryDb>,
    pub library_index_db: Arc<shade_io::LibraryIndexDb>,
    pub thumbnail_cache: Arc<shade_io::ThumbnailCacheDb>,
    pub render_sender: crossbeam_channel::Sender<RenderJob>,
    pub thumbnail_raw_queue:
        Arc<shade_io::ThumbnailQueue<shade_io::ThumbnailResponseSender>>,
    pub thumbnail_render_sender: crossbeam_channel::Sender<ThumbnailRenderJob>,
    pub thumbnail_decode_semaphore: Arc<tokio::sync::Semaphore>,
    pub thumbnail_progress: Arc<ThumbnailProgress>,
    pub tagging: ThumbnailTaggingService,
    /// Lazy SAM2.1 picker and the embedding of the frame being picked.
    pub subject: Arc<SubjectService>,
    pub library_scan: Arc<shade_io::LibraryScanService>,
    pub s3_library_scan: Arc<shade_io::S3LibraryScanService>,
    pub camera_discovery: Arc<shade_io::CameraDiscoveryService>,
    pub camera_thumbnails: Arc<shade_io::CameraThumbnailService>,
    /// Set once during [`App::start`].
    pub p2p: OnceLock<Arc<shade_io::p2p::LocalPeerDiscovery>>,
    pub awareness: Arc<tokio::sync::Mutex<shade_io::p2p::AwarenessState>>,
    /// Serializes pairing prompts (inbound and outbound).
    pub pairing_lock: Arc<tokio::sync::Mutex<()>>,
    pub library_sync_wake: Arc<tokio::sync::Notify>,
    pub peer_sync_wake: Arc<tokio::sync::Notify>,
}

impl App {
    /// Open databases, spawn workers and background services, bind p2p and
    /// prime missing library indexes. Must run inside a multi-threaded tokio
    /// runtime, which keeps driving the spawned background tasks.
    pub async fn start(
        host: Arc<dyn AppHost>,
        paths: AppPaths,
        device_name: String,
    ) -> Result<Arc<App>, String> {
        let library_db =
            Arc::new(shade_io::init_library_db(&paths.library_db_path()).await?);
        let library_index_db = Arc::new(
            shade_io::LibraryIndexDb::open(&paths.library_index_db_path()).await?,
        );
        let scan_progress = |host: Arc<dyn AppHost>| {
            move |library_id: &str, scanned: u64, total: u64| {
                host.emit(AppEvent::LibraryScanProgress {
                    library_id: library_id.to_owned(),
                    scanned,
                    total,
                })
            }
        };
        let scan_complete = |host: Arc<dyn AppHost>| {
            move |library_id: &str| {
                host.emit(AppEvent::LibraryScanComplete {
                    library_id: library_id.to_owned(),
                })
            }
        };
        let library_scan = shade_io::LibraryScanService::new(
            library_index_db.clone(),
            scan_progress(host.clone()),
            scan_complete(host.clone()),
        );
        let s3_library_scan = shade_io::S3LibraryScanService::new(
            library_index_db.clone(),
            scan_progress(host.clone()),
            scan_complete(host.clone()),
        );
        let thumbnail_cache = Arc::new(
            shade_io::ThumbnailCacheDb::open(&paths.thumbnail_cache_db_path()).await?,
        );
        let app = Arc::new(App {
            render_sender: spawn_render_worker(host.clone()),
            thumbnail_raw_queue: shade_io::spawn_thumbnail_workers(1),
            thumbnail_render_sender: spawn_thumbnail_render_worker(),
            thumbnail_decode_semaphore: Arc::new(tokio::sync::Semaphore::new(2)),
            thumbnail_progress: ThumbnailProgress::new(host.clone()),
            tagging: spawn_thumbnail_tagging_worker(&paths, library_db.clone())?,
            subject: Arc::new(SubjectService::new()),
            camera_discovery: shade_io::CameraDiscoveryService::new(),
            camera_thumbnails: shade_io::CameraThumbnailService::new(),
            p2p: OnceLock::new(),
            awareness: Arc::new(tokio::sync::Mutex::new(
                shade_io::p2p::AwarenessState::default(),
            )),
            pairing_lock: Arc::new(tokio::sync::Mutex::new(())),
            library_sync_wake: Arc::new(tokio::sync::Notify::new()),
            peer_sync_wake: Arc::new(tokio::sync::Notify::new()),
            editor: Mutex::new(EditorState::default()),
            host,
            paths,
            library_db,
            library_index_db,
            thumbnail_cache,
            library_scan,
            s3_library_scan,
        });
        let secret_key = app.load_p2p_secret_key()?;
        let p2p = shade_io::p2p::LocalPeerDiscovery::bind_with_name(
            device_name,
            secret_key,
            Arc::new(AppPeerProvider {
                app: Arc::downgrade(&app),
            }),
        )
        .await
        .map_err(|error| error.to_string())?;
        app.save_p2p_secret_key(p2p.secret_key_bytes())?;
        app.p2p
            .set(Arc::new(p2p))
            .map_err(|_| "p2p already initialized".to_string())?;
        app.spawn_camera_discovery();
        app.prime_missing_library_indexes().await?;
        app.spawn_library_sync_scheduler();
        app.spawn_peer_sync();
        Ok(app)
    }

    pub fn emit(&self, event: AppEvent) {
        self.host.emit(event);
    }

    pub async fn library_db_conn(
        &self,
    ) -> tokio::sync::MutexGuard<'_, libsql::Connection> {
        self.library_db.conn().await
    }

    pub fn require_p2p(&self) -> Result<Arc<shade_io::p2p::LocalPeerDiscovery>, String> {
        self.p2p
            .get()
            .cloned()
            .ok_or_else(|| "p2p is not initialized".to_string())
    }

    pub fn editor(&self) -> MutexGuard<'_, EditorState> {
        // Recover from poisoned locks. The only operations that hold this mutex
        // are short-lived state reads/writes — none leave `EditorState` in a
        // half-mutated form, and the panics we have actually seen (cosmic-text
        // "no default font found" during render) happen on worker threads that
        // never even touch the editor lock. Surfacing a permanent
        // "lock poisoned" error here would brick the whole app for the rest of
        // the session whenever any unrelated background panic occurred.
        self.editor.lock().unwrap_or_else(|poisoned| {
            log::warn!("editor state mutex was poisoned; recovering inner state");
            poisoned.into_inner()
        })
    }

    /// Record the current layer stack in the undo history and push its
    /// snapshot to the host.
    pub fn broadcast_layer_stack(&self) {
        self.record_layer_stack(false);
    }

    /// Record the current layer stack as its own undo step and push its
    /// snapshot to the host. Discrete gestures use this so they never merge
    /// into the previous step.
    pub fn broadcast_layer_stack_step(&self) {
        self.record_layer_stack(true);
    }

    fn record_layer_stack(&self, step: bool) {
        {
            let mut st = self.editor();
            let st = &mut *st;
            if step {
                st.history.record_step(&st.stack, now_ms());
            } else {
                st.history.record(&st.stack, now_ms());
            }
        }
        self.emit_layer_stack();
    }

    /// Push the current layer stack snapshot to the host.
    pub fn emit_layer_stack(&self) {
        let stack = self.editor().layer_stack_info();
        self.emit(AppEvent::LayerStackSnapshot { stack });
    }

    /// Step the document back one history step (persisted + broadcast).
    pub async fn undo(&self) -> Result<(), String> {
        let changed = {
            let mut st = self.editor();
            let st = &mut *st;
            st.history.undo(&mut st.stack)
        };
        if changed {
            self.commit_editor_change().await?;
        }
        Ok(())
    }

    pub async fn redo(&self) -> Result<(), String> {
        let changed = {
            let mut st = self.editor();
            let st = &mut *st;
            st.history.redo(&mut st.stack)
        };
        if changed {
            self.commit_editor_change().await?;
        }
        Ok(())
    }

    /// Persist the in-progress edit version and broadcast the resulting stack.
    pub async fn commit_editor_change(&self) -> Result<String, String> {
        let id = self.persist_current_edit_version().await?;
        self.broadcast_layer_stack();
        Ok(id)
    }

    /// Persist the in-progress edit version and record it as its own undo
    /// step, then broadcast the resulting stack.
    pub async fn commit_editor_change_step(&self) -> Result<String, String> {
        let id = self.persist_current_edit_version().await?;
        self.broadcast_layer_stack_step();
        Ok(id)
    }

    /// Run a pure editor mutation, then persist + broadcast.
    pub async fn edit<T>(
        &self,
        mutate: impl FnOnce(&mut EditorState) -> Result<T, String>,
    ) -> Result<T, String> {
        let result = mutate(&mut self.editor())?;
        self.commit_editor_change().await?;
        Ok(result)
    }

    /// Run a pure editor mutation and push the result to the host without
    /// persisting it or recording history (a drag tick); a later
    /// [`App::commit_editor_change`] does both for the whole drag.
    pub fn edit_live<T>(
        &self,
        mutate: impl FnOnce(&mut EditorState) -> Result<T, String>,
    ) -> Result<T, String> {
        let result = mutate(&mut self.editor())?;
        self.emit_layer_stack();
        Ok(result)
    }
}

/// Wall clock in milliseconds, for history merging.
pub fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock is before the unix epoch")
        .as_secs_f64()
        * 1000.0
}
