use crate::config::load_app_config;
use crate::media_libraries::{
    list_s3_remote_names, require_local_library_path, resolve_desktop_library_path,
    resolve_s3_library_config, s3_upload_object_key,
};
use crate::paths::library_sync_dir;
use crate::peers::require_p2p;
use shade_io::{is_supported_library_image, scan_directory_images};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tauri::Manager;

const LIBRARY_SYNC_INTERVAL: Duration = Duration::from_secs(5 * 60);
const BETWEEN_LIBRARY_SYNC_DELAY: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct LibrarySyncScheduler {
    wake: Arc<tokio::sync::Notify>,
}

impl LibrarySyncScheduler {
    pub(crate) fn wake(&self) {
        self.wake.notify_one();
    }
}

pub(crate) fn spawn_library_sync_scheduler<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> LibrarySyncScheduler {
    let scheduler = LibrarySyncScheduler {
        wake: Arc::new(tokio::sync::Notify::new()),
    };
    let wake = scheduler.wake.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            sync_configured_libraries(&app).await;
            tokio::select! {
                _ = tokio::time::sleep(LIBRARY_SYNC_INTERVAL) => {}
                _ = wake.notified() => {}
            }
        }
    });
    scheduler
}

async fn sync_configured_libraries<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let library_ids = match configured_sync_library_ids() {
        Ok(library_ids) => library_ids,
        Err(error) => {
            eprintln!("failed to load sync library configuration: {error}");
            return;
        }
    };
    for (index, library_id) in library_ids.iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(BETWEEN_LIBRARY_SYNC_DELAY).await;
        }
        let p2p = app.state::<crate::P2pState>();
        if let Err(error) = sync_library(app.clone(), library_id.clone(), p2p).await {
            eprintln!("failed to sync library {library_id}: {error}");
        }
    }
}

fn configured_sync_library_ids() -> Result<Vec<String>, String> {
    let config = load_app_config()?;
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

    Ok(ordered_ids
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
        .collect())
}

pub async fn sync_library<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    library_id: String,
    p2p: tauri::State<'_, crate::P2pState>,
) -> Result<(), String> {
    if shade_io::is_s3_library_id(&library_id) {
        sync_download_s3(&app, &library_id).await
    } else if library_id.starts_with("peer:") {
        sync_download_peer(&app, &library_id, &p2p).await
    } else {
        sync_upload_local(&app, &library_id).await
    }
}
pub(crate) async fn sync_download_s3<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    library_id: &str,
) -> Result<(), String> {
    let sync_dir = library_sync_dir(library_id)?;
    let config = resolve_s3_library_config(library_id)?;
    let objects = shade_io::list_s3_objects(&config).await?;
    let entries: Vec<_> = objects
        .into_iter()
        .filter(|entry| is_supported_library_image(Path::new(&entry.key)))
        .collect();
    let total = entries.len();
    for (i, entry) in entries.iter().enumerate() {
        let file_name = entry
            .key
            .rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or(&entry.key)
            .to_string();
        let dest = sync_dir.join(&file_name);
        if dest.exists() {
            continue;
        }
        broadcast_sync_progress(app, library_id, total, i, Some(file_name.clone()));
        let bytes = shade_io::get_s3_object_bytes(&config, &entry.key).await?;
        std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
    }
    emit_sync_complete(app, library_id, total);
    Ok(())
}
pub(crate) async fn sync_download_peer<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    library_id: &str,
    p2p: &tauri::State<'_, crate::P2pState>,
) -> Result<(), String> {
    let sync_dir = library_sync_dir(library_id)?;
    let peer_endpoint_id = library_id
        .strip_prefix("peer:")
        .expect("peer: prefix already checked");
    let p2p_handle = require_p2p(p2p).await?;
    let pictures = p2p_handle
        .list_peer_pictures(peer_endpoint_id)
        .await
        .map_err(|e| e.to_string())?;
    let total = pictures.len();
    for (i, picture) in pictures.iter().enumerate() {
        let dest = sync_dir.join(&picture.name);
        if dest.exists() {
            continue;
        }
        broadcast_sync_progress(app, library_id, total, i, Some(picture.name.clone()));
        let bytes = p2p_handle
            .get_peer_image_bytes(peer_endpoint_id, &picture.id)
            .await
            .map_err(|e| e.to_string())?;
        std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
    }
    emit_sync_complete(app, library_id, total);
    Ok(())
}
pub(crate) async fn sync_upload_local<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    library_id: &str,
) -> Result<(), String> {
    let library_path =
        require_local_library_path(resolve_desktop_library_path(library_id)?)?;
    let local_files = scan_directory_images(&library_path)?;
    if local_files.is_empty() {
        return Ok(());
    }

    let config = load_app_config()?;
    let target_id = config
        .sync_targets
        .get(library_id)
        .ok_or_else(|| format!("no sync target configured for library: {library_id}"))?;
    let target = resolve_s3_library_config(target_id)?;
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
        broadcast_sync_progress(
            app,
            library_id,
            total,
            completed,
            Some(file_name.to_owned()),
        );
        let bytes = std::fs::read(local_path).map_err(|e| e.to_string())?;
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
    emit_sync_complete(app, library_id, total);
    Ok(())
}
pub(crate) fn broadcast_sync_progress<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    library_id: &str,
    total: usize,
    completed: usize,
    current_name: Option<String>,
) {
    crate::channel_server::channel_from_app(app).send_blocking(
        crate::ChannelMessage::LibrarySyncProgress {
            library_id: library_id.to_owned(),
            total: total as u64,
            completed: completed as u64,
            current_name,
        },
    );
}
pub(crate) fn emit_sync_complete<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    library_id: &str,
    total: usize,
) {
    broadcast_sync_progress(app, library_id, total, total, None);
}
