use crate::library_index::{
    delete_persisted_library_index_item, is_supported_library_image,
    load_persisted_library_index_by_root, picture_display_name,
    replace_persisted_library_index_by_root, sort_indexed_library_items,
    upsert_library_index_items, IndexedLibraryImage, LibraryIndexDb,
};
use crate::library_scan_service::{flush_library_scan_batch, LibraryScanSnapshot};
use crate::library_source::{
    format_s3_library_detail, head_s3_object_modified_at, list_s3_objects_page,
    media_path_for_s3_object, s3_library_id, S3LibraryConfig,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const S3_INDEX_STALE_AFTER_MS: u64 = 12 * 60 * 60 * 1000;

pub struct S3LibraryScanService {
    pub scans: Mutex<HashMap<String, Arc<Mutex<LibraryScanSnapshot>>>>,
    pub index_db: Arc<LibraryIndexDb>,
    on_progress: Arc<dyn Fn(&str, u64, u64) + Send + Sync>,
    on_complete: Arc<dyn Fn(&str) + Send + Sync>,
}

impl S3LibraryScanService {
    pub fn new(
        index_db: Arc<LibraryIndexDb>,
        on_progress: impl Fn(&str, u64, u64) + Send + Sync + 'static,
        on_complete: impl Fn(&str) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            scans: Mutex::new(HashMap::new()),
            index_db,
            on_progress: Arc::new(on_progress),
            on_complete: Arc::new(on_complete),
        })
    }

    pub async fn ensure_snapshot_for_library(
        &self,
        config: &S3LibraryConfig,
    ) -> Result<(Arc<Mutex<LibraryScanSnapshot>>, bool), String> {
        let library_id = s3_library_id(&config.id);
        if let Some(snapshot) = self
            .scans
            .lock()
            .map_err(|_| "S3 library scan lock poisoned".to_string())?
            .get(&library_id)
            .cloned()
        {
            return Ok((snapshot, false));
        }
        let persisted = load_persisted_library_index_by_root(
            &self.index_db,
            &library_id,
            &format_s3_library_detail(config),
        )
        .await?;
        let should_scan = persisted.as_ref().is_none_or(|listing| {
            s3_index_is_stale(listing.indexed_at, current_time_millis())
        });
        let completed_at = persisted.as_ref().map(|listing| listing.indexed_at);
        let snapshot = Arc::new(Mutex::new(LibraryScanSnapshot {
            items: persisted.map(|listing| listing.items).unwrap_or_default(),
            is_scanning: false,
            is_complete: !should_scan,
            error: None,
            completed_at,
        }));
        let snapshot = {
            let mut scans = self
                .scans
                .lock()
                .map_err(|_| "S3 library scan lock poisoned".to_string())?;
            scans
                .entry(library_id)
                .or_insert_with(|| snapshot.clone())
                .clone()
        };
        Ok((snapshot, should_scan))
    }

    pub async fn snapshot_for_library(
        self: &Arc<Self>,
        config: &S3LibraryConfig,
    ) -> Result<LibraryScanSnapshot, String> {
        let (snapshot, should_scan) = self.ensure_snapshot_for_library(config).await?;
        if should_scan {
            start_s3_library_scan(
                snapshot.clone(),
                self.index_db.clone(),
                config.clone(),
                self.on_progress.clone(),
                self.on_complete.clone(),
            )?;
        }
        let snapshot = snapshot
            .lock()
            .map_err(|_| "S3 library scan snapshot lock poisoned".to_string())?
            .clone();
        if let Some(error) = &snapshot.error {
            return Err(error.clone());
        }
        Ok(snapshot)
    }

    pub async fn request_refresh(
        self: &Arc<Self>,
        config: &S3LibraryConfig,
    ) -> Result<bool, String> {
        let (snapshot, _) = self.ensure_snapshot_for_library(config).await?;
        {
            let guard = snapshot
                .lock()
                .map_err(|_| "S3 library scan snapshot lock poisoned".to_string())?;
            if guard.is_scanning {
                return Ok(false);
            }
        }
        start_s3_library_scan(
            snapshot,
            self.index_db.clone(),
            config.clone(),
            self.on_progress.clone(),
            self.on_complete.clone(),
        )?;
        Ok(true)
    }

    pub async fn refresh_library(
        self: &Arc<Self>,
        config: &S3LibraryConfig,
    ) -> Result<(), String> {
        // A scan already under way covers this request too.
        self.request_refresh(config).await?;
        Ok(())
    }

    pub async fn remove_item(&self, library_id: &str, path: &str) -> Result<(), String> {
        delete_persisted_library_index_item(&self.index_db, library_id, path).await?;
        if let Ok(scans) = self.scans.lock() {
            if let Some(snapshot) = scans.get(library_id) {
                if let Ok(mut guard) = snapshot.lock() {
                    guard.items.retain(|item| item.path != path);
                }
            }
        }
        Ok(())
    }

    pub fn remove_library(&self, library_id: &str) -> Result<(), String> {
        self.scans
            .lock()
            .map_err(|_| "S3 library scan lock poisoned".to_string())?
            .remove(library_id);
        Ok(())
    }
}

fn current_time_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

fn s3_index_is_stale(indexed_at: u64, now: u64) -> bool {
    now.saturating_sub(indexed_at) >= S3_INDEX_STALE_AFTER_MS
}

pub fn start_s3_library_scan(
    snapshot: Arc<Mutex<LibraryScanSnapshot>>,
    index_db: Arc<LibraryIndexDb>,
    config: S3LibraryConfig,
    on_progress: Arc<dyn Fn(&str, u64, u64) + Send + Sync>,
    on_complete: Arc<dyn Fn(&str) + Send + Sync>,
) -> Result<(), String> {
    let library_id = s3_library_id(&config.id);
    let root = format_s3_library_detail(&config);
    {
        let mut guard = snapshot
            .lock()
            .map_err(|_| "S3 library scan snapshot lock poisoned".to_string())?;
        if guard.is_scanning {
            return Err(format!(
                "library index refresh already running: {library_id}"
            ));
        }
        guard.is_scanning = true;
        guard.is_complete = false;
        guard.error = None;
        guard.completed_at = None;
    }
    std::thread::Builder::new()
        .name("shade-s3-library-scan".into())
        .spawn(move || {
            // Show the scan at once: listing a large bucket can take a while
            // before the first page reports a count.
            on_progress(&library_id, 0, 0);
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let items = scan_s3_library_into_snapshot(
                            &config,
                            &snapshot,
                            &index_db,
                            &*on_progress,
                        )
                        .await?;
                        let indexed_at = replace_persisted_library_index_by_root(
                            &index_db,
                            &library_id,
                            &root,
                            &items,
                        )
                        .await?;
                        Ok::<(Vec<IndexedLibraryImage>, u64), String>((items, indexed_at))
                    })
                });
            let mut guard = snapshot
                .lock()
                .expect("S3 library scan snapshot lock poisoned");
            match result {
                Ok((items, indexed_at)) => {
                    guard.items = items;
                    guard.completed_at = Some(indexed_at);
                }
                Err(error) => {
                    guard.error = Some(error);
                }
            }
            guard.is_scanning = false;
            guard.is_complete = true;
            drop(guard);
            on_complete(&library_id);
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub async fn scan_s3_library_into_snapshot(
    config: &S3LibraryConfig,
    snapshot: &Arc<Mutex<LibraryScanSnapshot>>,
    index_db: &LibraryIndexDb,
    on_progress: &dyn Fn(&str, u64, u64),
) -> Result<Vec<IndexedLibraryImage>, String> {
    let library_id = s3_library_id(&config.id);
    let root = format_s3_library_detail(config);
    // A rescan keeps showing the previous index and swaps in the new one at
    // the end; only a first scan fills the snapshot as items arrive. Objects
    // the previous index already knows keep their time and skip the HEAD —
    // that per-object round trip is what makes a large bucket's scan slow.
    let (incremental, known) = {
        let guard = snapshot
            .lock()
            .map_err(|_| "S3 library scan snapshot lock poisoned".to_string())?;
        let known: HashMap<String, Option<u64>> = guard
            .items
            .iter()
            .map(|item| (item.path.clone(), item.modified_at))
            .collect();
        (guard.items.is_empty(), known)
    };

    // Collect all image objects across all pages first (listing is fast).
    // Paginate with `start-after=<last key>` and stop only on an empty page —
    // see `list_s3_objects` for why `IsTruncated` can't be trusted here.
    let mut image_objects = Vec::new();
    let mut start_after: Option<String> = None;
    loop {
        let page = list_s3_objects_page(config, start_after.as_deref()).await?;
        let Some(last_key) = page.objects.last().map(|object| object.key.clone()) else {
            break;
        };
        // Forward-progress guard against a server that ignores `start-after`.
        if start_after
            .as_deref()
            .is_some_and(|prev| last_key.as_str() <= prev)
        {
            break;
        }
        for object in page.objects {
            if is_supported_library_image(Path::new(&object.key)) {
                image_objects.push(object);
            }
        }
        start_after = Some(last_key);
        // Listing is slow on large buckets; report what is known so far.
        on_progress(&library_id, 0, image_objects.len() as u64);
    }

    // Fire HEAD requests with bounded concurrency, draining incrementally so the UI
    // can show results as they arrive rather than waiting for all 40k objects.
    // Matched to `s3_head_semaphore` / the connection pool size: with the idle
    // pool re-enabled these reuse a fixed set of connections rather than each
    // opening a fresh TCP+TLS handshake, so higher concurrency is cheaper on the
    // endpoint than it was when every request churned a new connection.
    const MAX_CONCURRENT: usize = 16;
    // HEAD results are saved to the index in batches, so a scan cut short
    // (the app closed) resumes from where it got to instead of starting over.
    const BATCH_SIZE: usize = 64;
    // Each progress event makes the host reload the grid; keep them coarse.
    const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

    let total = image_objects.len() as u64;
    let mut all_items = Vec::with_capacity(image_objects.len());
    let mut to_head = Vec::new();
    for object in image_objects {
        let path = media_path_for_s3_object(&config.id, &object.key);
        match known.get(&path) {
            Some(modified_at) => all_items.push(IndexedLibraryImage {
                name: picture_display_name(&object.key),
                path,
                modified_at: modified_at.or(object.modified_at),
                rating: None,
            }),
            None => to_head.push(object),
        }
    }
    on_progress(&library_id, all_items.len() as u64, total);
    let mut last_progress = Instant::now();

    let mut join_set = tokio::task::JoinSet::new();
    let mut pending = to_head.into_iter();

    for object in pending.by_ref().take(MAX_CONCURRENT) {
        let config = config.clone();
        join_set.spawn(async move {
            let atime = head_s3_object_modified_at(&config, &object.key).await;
            (object, atime)
        });
    }

    let mut batch: Vec<IndexedLibraryImage> = Vec::with_capacity(BATCH_SIZE);

    while let Some(result) = join_set.join_next().await {
        let (object, atime) = result.map_err(|e| e.to_string())?;
        // A single object's HEAD failing (timeout, transient network error)
        // must not abort the whole reindex — fall back to the modified time
        // from the listing for that object and keep going.
        let modified_at = match atime {
            Ok(value) => value.or(object.modified_at),
            Err(error) => {
                eprintln!(
                    "shade: HEAD failed for {} during reindex, using listing time: {error}",
                    object.key
                );
                object.modified_at
            }
        };
        let item = IndexedLibraryImage {
            name: picture_display_name(&object.key),
            path: media_path_for_s3_object(&config.id, &object.key),
            modified_at,
            rating: None,
        };
        batch.push(item.clone());
        all_items.push(item);

        if let Some(next_object) = pending.next() {
            let config = config.clone();
            join_set.spawn(async move {
                let atime = head_s3_object_modified_at(&config, &next_object.key).await;
                (next_object, atime)
            });
        }

        if batch.len() >= BATCH_SIZE {
            save_s3_scan_batch(index_db, &library_id, &root, snapshot, incremental, &mut batch)
                .await?;
        }
        if last_progress.elapsed() >= PROGRESS_INTERVAL {
            last_progress = Instant::now();
            on_progress(&library_id, all_items.len() as u64, total);
        }
    }

    save_s3_scan_batch(index_db, &library_id, &root, snapshot, incremental, &mut batch)
        .await?;
    on_progress(&library_id, all_items.len() as u64, total);

    sort_indexed_library_items(&mut all_items);
    Ok(all_items)
}

/// Persist one batch of HEAD results (best effort — the final replace writes
/// everything again) and, on a first scan, show it in the grid.
async fn save_s3_scan_batch(
    index_db: &LibraryIndexDb,
    library_id: &str,
    root: &str,
    snapshot: &Arc<Mutex<LibraryScanSnapshot>>,
    incremental: bool,
    batch: &mut Vec<IndexedLibraryImage>,
) -> Result<(), String> {
    if batch.is_empty() {
        return Ok(());
    }
    if let Err(error) = upsert_library_index_items(index_db, library_id, root, batch).await {
        eprintln!("shade: failed to save S3 scan progress for {library_id}: {error}");
    }
    if incremental {
        flush_library_scan_batch(snapshot, batch)?;
    }
    batch.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{s3_index_is_stale, S3_INDEX_STALE_AFTER_MS};

    #[test]
    fn s3_index_becomes_stale_after_refresh_window() {
        assert!(!s3_index_is_stale(1_000, 1_000));
        assert!(!s3_index_is_stale(
            1_000,
            1_000 + S3_INDEX_STALE_AFTER_MS - 1
        ));
        assert!(s3_index_is_stale(1_000, 1_000 + S3_INDEX_STALE_AFTER_MS));
    }
}
