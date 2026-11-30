use crate::native::app::App;
use crate::native::events::AppEvent;
use crate::native::media_libraries::{
    list_s3_remote_names, require_local_library_path, s3_upload_object_key,
};
use shade_io::{is_supported_library_image, scan_directory_images};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub const LIBRARY_SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// Retry sooner after a failure, e.g. a peer that went to sleep mid-sync;
/// already downloaded files are skipped, so the retry resumes.
pub const LIBRARY_SYNC_RETRY_DELAY: Duration = Duration::from_secs(30);
pub const BETWEEN_LIBRARY_SYNC_DELAY: Duration = Duration::from_secs(2);

/// Libraries in sync mode that have something to sync with, in library order.
pub fn configured_sync_library_ids(config: &shade_io::AppConfig) -> Vec<String> {
    let mut known_library_ids = HashSet::from(["pictures".to_string()]);
    for library in &config.libraries {
        known_library_ids.insert(shade_io::library_config_id(library));
    }
    let mut ordered_ids = config.library_order.clone();
    for library_id in &known_library_ids {
        if !ordered_ids.iter().any(|candidate| candidate == library_id) {
            ordered_ids.push(library_id.clone());
        }
    }
    ordered_ids
        .into_iter()
        .filter(|library_id| known_library_ids.contains(library_id))
        .filter(|library_id| {
            config.library_modes.get(library_id) == Some(&shade_io::LibraryMode::Sync)
        })
        .filter(|library_id| {
            shade_io::is_s3_library_id(library_id)
                || library_id.starts_with("peer:")
                || config.sync_targets.contains_key(library_id)
        })
        .collect()
}

impl App {
    /// Sync all sync-mode libraries every [`LIBRARY_SYNC_INTERVAL`] or when
    /// woken by [`App::wake_library_sync`]. Runs for the app's lifetime.
    pub fn spawn_library_sync_scheduler(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let wake = self.library_sync_wake.clone();
        tokio::spawn(async move {
            while let Some(app) = weak.upgrade() {
                let failed = app.sync_configured_libraries().await;
                drop(app);
                let delay = if failed {
                    LIBRARY_SYNC_RETRY_DELAY
                } else {
                    LIBRARY_SYNC_INTERVAL
                };
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = wake.notified() => {}
                }
            }
        });
    }
    pub fn wake_library_sync(&self) {
        self.library_sync_wake.notify_one();
    }
    /// Returns whether any library failed to sync.
    pub async fn sync_configured_libraries(&self) -> bool {
        let library_ids = match self.load_app_config() {
            Ok(config) => configured_sync_library_ids(&config),
            Err(error) => {
                log::error!("failed to load sync library configuration: {error}");
                return true;
            }
        };
        let mut failed = false;
        for (index, library_id) in library_ids.iter().enumerate() {
            if index > 0 {
                tokio::time::sleep(BETWEEN_LIBRARY_SYNC_DELAY).await;
            }
            log::info!("syncing library {library_id}");
            self.emit(AppEvent::LibrarySyncStarted {
                library_id: library_id.clone(),
            });
            match self.sync_library(library_id).await {
                Ok(()) => {
                    log::info!("synced library {library_id}");
                    self.emit(AppEvent::LibrarySyncFinished {
                        library_id: library_id.clone(),
                        error: None,
                    });
                }
                Err(error) => {
                    log::error!("failed to sync library {library_id}: {error}");
                    self.broadcast_sync_progress(library_id, 0, 0, None);
                    self.emit(AppEvent::LibrarySyncFinished {
                        library_id: library_id.clone(),
                        error: Some(error.to_string()),
                    });
                    failed = true;
                }
            }
        }
        failed
    }
    pub async fn sync_library(&self, library_id: &str) -> crate::Result<()> {
        if shade_io::is_s3_library_id(library_id) {
            self.sync_download_s3(library_id).await
        } else if library_id.starts_with("peer:") {
            self.sync_download_peer(library_id).await
        } else {
            self.sync_upload_local(library_id).await
        }
    }
    pub async fn sync_download_s3(&self, library_id: &str) -> crate::Result<()> {
        let sync_dir = self.paths.library_sync_dir(library_id)?;
        let config = self.resolve_s3_library_config(library_id)?;
        let entries: Vec<_> = shade_io::list_s3_objects(&config)
            .await?
            .into_iter()
            .filter(|entry| is_supported_library_image(Path::new(&entry.key)))
            .collect();
        let total = entries.len();
        for (i, entry) in entries.iter().enumerate() {
            let file_name =
                crate::native::image_loaders::object_key_file_name(&entry.key);
            let dest = sync_dir.join(&file_name);
            if dest.exists() {
                continue;
            }
            self.broadcast_sync_progress(library_id, total, i, Some(file_name));
            let bytes = shade_io::get_s3_object_bytes(&config, &entry.key).await?;
            std::fs::write(&dest, &bytes).map_err(crate::Error::from)?;
        }
        self.broadcast_sync_progress(library_id, total, total, None);
        Ok(())
    }
    pub async fn sync_download_peer(&self, library_id: &str) -> crate::Result<()> {
        let sync_dir = self.paths.library_sync_dir(library_id)?;
        let peer_endpoint_id = library_id
            .strip_prefix("peer:")
            .expect("peer: prefix already checked");
        let p2p = self.require_p2p()?;
        let pictures = p2p
            .list_peer_pictures(peer_endpoint_id)
            .await
            .map_err(crate::Error::from)?;
        let total = pictures.len();
        for (i, picture) in pictures.iter().enumerate() {
            let dest = sync_dir.join(&picture.name);
            if dest.exists() {
                continue;
            }
            self.broadcast_sync_progress(
                library_id,
                total,
                i,
                Some(picture.name.clone()),
            );
            let bytes = p2p
                .get_peer_image_bytes(peer_endpoint_id, &picture.id)
                .await
                .map_err(crate::Error::from)?;
            std::fs::write(&dest, &bytes).map_err(crate::Error::from)?;
        }
        self.broadcast_sync_progress(library_id, total, total, None);
        Ok(())
    }
    pub async fn sync_upload_local(&self, library_id: &str) -> crate::Result<()> {
        let library_path =
            require_local_library_path(self.resolve_desktop_library_path(library_id)?)?;
        let local_files = scan_directory_images(&library_path)?;
        if local_files.is_empty() {
            return Ok(());
        }
        let config = self.load_app_config()?;
        let target_id = config.sync_targets.get(library_id).ok_or_else(|| {
            format!("no sync target configured for library: {library_id}")
        })?;
        let target = self.resolve_s3_library_config(target_id)?;
        let remote_names = list_s3_remote_names(&target).await?;
        let total = local_files.len();
        let mut completed = 0;
        for local_file in &local_files {
            let local_path = Path::new(&local_file.path);
            let file_name = local_path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("invalid file name: {}", local_file.path))?;
            if remote_names.contains(file_name) {
                completed += 1;
                continue;
            }
            self.broadcast_sync_progress(
                library_id,
                total,
                completed,
                Some(file_name.to_owned()),
            );
            let bytes = std::fs::read(local_path).map_err(crate::Error::from)?;
            let key = s3_upload_object_key(&target, file_name);
            shade_io::put_s3_object_bytes_with_atime(
                &target,
                &key,
                &bytes,
                local_file.modified_at,
            )
            .await?;
            completed += 1;
        }
        self.broadcast_sync_progress(library_id, total, total, None);
        Ok(())
    }
    pub fn broadcast_sync_progress(
        &self,
        library_id: &str,
        total: usize,
        completed: usize,
        current_name: Option<String>,
    ) {
        self.emit(AppEvent::LibrarySyncProgress {
            library_id: library_id.to_owned(),
            total: total as u64,
            completed: completed as u64,
            current_name,
        });
    }
}
