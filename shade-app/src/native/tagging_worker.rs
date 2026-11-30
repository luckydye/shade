//! Background auto-tagging of generated thumbnails with SigLIP2. Only one
//! process per machine runs the model (guarded by a lock file); others stay
//! passive and enqueueing is a no-op.

use crate::native::app::App;
use crate::native::paths::AppPaths;
use shade_io::ThumbnailCacheEntry;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct ThumbnailTaggingService {
    pub sender: Option<crossbeam_channel::Sender<ThumbnailCacheEntry>>,
    pub pending_fingerprints: Arc<Mutex<HashSet<String>>>,
    pub lock_file: Arc<Option<std::fs::File>>,
}

impl ThumbnailTaggingService {
    pub fn passive() -> Self {
        Self {
            sender: None,
            pending_fingerprints: Arc::new(Mutex::new(HashSet::new())),
            lock_file: Arc::new(None),
        }
    }

    pub fn enqueue(&self, entry: ThumbnailCacheEntry) -> crate::Result<()> {
        let Some(sender) = &self.sender else {
            return Ok(());
        };
        if !self.pending()?.insert(entry.fingerprint.clone()) {
            return Ok(());
        }
        if let Err(error) = sender.send(entry.clone()) {
            self.pending()?.remove(&entry.fingerprint);
            return Err(crate::Error::Internal(error.to_string()));
        }
        Ok(())
    }

    pub fn finish(&self, fingerprint: &str) -> crate::Result<()> {
        self.pending()?.remove(fingerprint);
        Ok(())
    }

    pub fn pending(&self) -> crate::Result<std::sync::MutexGuard<'_, HashSet<String>>> {
        self.pending_fingerprints
            .lock()
            .map_err(|_| crate::Error::Internal("thumbnail tagging pending set lock poisoned".into()))
    }
}

/// Start the tagging worker thread when this process wins the lock file and
/// the model is present; otherwise return a passive service.
pub fn spawn_thumbnail_tagging_worker(
    paths: &AppPaths,
    library_db: Arc<shade_io::LibraryDb>,
) -> crate::Result<ThumbnailTaggingService> {
    let pid = std::process::id();
    let Some(lock_file) = try_acquire_thumbnail_tagging_lock(paths)? else {
        log::info!("thumbnail tagging worker passive pid={pid}");
        return Ok(ThumbnailTaggingService::passive());
    };
    let model_dir = match thumbnail_tagging_model_dir() {
        Ok(model_dir) => model_dir,
        Err(error) => {
            log::warn!("thumbnail tagging disabled pid={pid}: {error}");
            return Ok(ThumbnailTaggingService::passive());
        }
    };
    let vocabulary =
        shade_tagging::photo_auto_tag_vocabulary().map_err(crate::Error::from)?;
    let (sender, receiver) = crossbeam_channel::unbounded::<ThumbnailCacheEntry>();
    log::info!("thumbnail tagging worker active pid={pid}");
    let service = ThumbnailTaggingService {
        sender: Some(sender),
        pending_fingerprints: Arc::new(Mutex::new(HashSet::new())),
        lock_file: Arc::new(Some(lock_file)),
    };
    let worker_service = service.clone();
    std::thread::Builder::new()
        .name("shade-thumbnail-tagging".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("failed to create thumbnail tagging runtime");
            let mut tagger: Option<shade_tagging::Siglip2Tagger> = None;
            log::info!("thumbnail tagging worker ready (lazy load) pid={pid}");
            loop {
                let entry = match receiver.recv_timeout(std::time::Duration::from_secs(60)) {
                    Ok(entry) => entry,
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        if tagger.is_some() {
                            log::info!("thumbnail tagging idle, unloading model pid={pid}");
                            tagger = None;
                        }
                        match receiver.recv() {
                            Ok(entry) => entry,
                            Err(_) => return,
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
                };
                if tagger.is_none() {
                    let mut config =
                        shade_tagging::Siglip2TaggerConfig::base_patch16_224(&model_dir);
                    config.acceptance_threshold = 0.03;
                    log::info!("thumbnail tagging loading model pid={pid}");
                    match shade_tagging::Siglip2Tagger::new(config) {
                        Ok(t) => tagger = Some(t),
                        Err(error) => {
                            log::error!(
                                "failed to initialize SigLIP2 thumbnail tagging model pid={pid}: {error}"
                            );
                            return;
                        }
                    }
                    log::info!("thumbnail tagging model loaded pid={pid}");
                }
                let fingerprint = entry.fingerprint.clone();
                if let Err(error) = process_thumbnail_tagging_entry(
                    &runtime,
                    &library_db,
                    tagger.as_mut().expect("tagger loaded above"),
                    &vocabulary,
                    entry,
                ) {
                    log::error!("thumbnail tagging failed for {fingerprint}: {error}");
                }
                worker_service
                    .finish(&fingerprint)
                    .expect("failed to mark thumbnail tagging job as finished");
            }
        })
        .map_err(crate::Error::from)?;
    Ok(service)
}

pub fn process_thumbnail_tagging_entry(
    runtime: &tokio::runtime::Runtime,
    library_db: &shade_io::LibraryDb,
    tagger: &mut shade_tagging::Siglip2Tagger,
    vocabulary: &[shade_tagging::TagVocabularyEntry],
    entry: ThumbnailCacheEntry,
) -> crate::Result<()> {
    use shade_io::media_metadata::{
        media_tags_exist, persist_media_tags, persist_media_tags_empty,
    };
    log::info!(
        "thumbnail tagging processing fingerprint={}",
        entry.fingerprint
    );
    if runtime.block_on(async {
        media_tags_exist(&*library_db.conn().await, &entry.fingerprint).await
    })? {
        log::info!(
            "thumbnail tagging skipped existing tags fingerprint={}",
            entry.fingerprint
        );
        return Ok(());
    }
    let image = image::load_from_memory(&entry.data).map_err(crate::Error::from)?;
    let result = tagger
        .tag_image_with_vocabulary(
            &shade_tagging::TagImage::from_dynamic_image(image),
            vocabulary,
        )
        .map_err(crate::Error::from)?;
    if result.tags.is_empty() {
        runtime.block_on(async {
            persist_media_tags_empty(&*library_db.conn().await, &entry.fingerprint).await
        })?;
        log::info!(
            "thumbnail tagging no tags fingerprint={}",
            entry.fingerprint
        );
        return Ok(());
    }
    let tags = result
        .tags
        .iter()
        .map(|tag| tag.label.clone())
        .collect::<Vec<_>>();
    runtime.block_on(async {
        persist_media_tags(&*library_db.conn().await, &entry.fingerprint, &tags).await
    })?;
    log::info!(
        "thumbnail tagging persisted fingerprint={} tags={}",
        entry.fingerprint,
        tags.join(",")
    );
    Ok(())
}

impl App {
    /// Re-enqueue cached thumbnails newer than the last persisted tag.
    pub async fn enqueue_existing_thumbnails_for_tagging(&self) -> crate::Result<()> {
        let last_tagged_at = shade_io::media_metadata::max_media_tag_updated_at(
            &*self.library_db_conn().await,
        )
        .await?;
        for entry in self
            .thumbnail_cache
            .list_entries_after(last_tagged_at)
            .await?
        {
            self.tagging.enqueue(entry)?;
        }
        Ok(())
    }
}

pub fn thumbnail_tagging_model_dir() -> crate::Result<std::path::PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("failed to resolve workspace root")?;
    let model_dir = root.join("models/siglip2-base-patch16-224-onnx");
    if !model_dir.is_dir() {
        return Err(format!(
            "thumbnail tagging model directory does not exist: {}",
            model_dir.display()
        ).into());
    }
    Ok(model_dir)
}

pub fn open_thumbnail_tagging_lock_file(
    paths: &AppPaths,
) -> crate::Result<std::fs::File> {
    std::fs::create_dir_all(&paths.config_dir).map_err(crate::Error::from)?;
    std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(paths.config_dir.join("thumbnail-tagging.lock"))
        .map_err(crate::Error::from)
}

#[cfg(target_os = "windows")]
pub fn try_acquire_thumbnail_tagging_lock(
    paths: &AppPaths,
) -> crate::Result<Option<std::fs::File>> {
    open_thumbnail_tagging_lock_file(paths).map(Some)
}

#[cfg(not(target_os = "windows"))]
pub fn try_acquire_thumbnail_tagging_lock(
    paths: &AppPaths,
) -> crate::Result<Option<std::fs::File>> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn flock(
            fd: std::os::raw::c_int,
            operation: std::os::raw::c_int,
        ) -> std::os::raw::c_int;
    }
    const LOCK_EX: std::os::raw::c_int = 2;
    const LOCK_NB: std::os::raw::c_int = 4;
    let lock_file = open_thumbnail_tagging_lock_file(paths)?;
    if unsafe { flock(lock_file.as_raw_fd(), LOCK_EX | LOCK_NB) } == 0 {
        return Ok(Some(lock_file));
    }
    let error = std::io::Error::last_os_error();
    let code = error.raw_os_error().unwrap_or_default();
    if code == 35 || code == 11 {
        return Ok(None);
    }
    Err(error.into())
}
