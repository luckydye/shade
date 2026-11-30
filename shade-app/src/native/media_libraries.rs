use crate::native::app::App;
use crate::native::config::ordered_library_entries;
use crate::native::events::AppEvent;
use crate::native::peers::peer_library_for_endpoint;
use serde::{Deserialize, Serialize};
use shade_io::{picture_display_name, scan_directory_images};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MediaLibrary {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub path: Option<String>,
    pub removable: bool,
    pub readonly: bool,
    pub is_online: Option<bool>,
    pub is_refreshing: Option<bool>,
    pub mode: String,
    pub sync_target: Option<String>,
}
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct LibraryImageMetadata {
    pub has_snapshots: bool,
    pub latest_snapshot_id: Option<String>,
    #[serde(default)]
    pub latest_snapshot_created_at: Option<i64>,
    pub rating: Option<u8>,
    #[serde(default)]
    pub tags: Vec<String>,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct LibraryImage {
    pub path: String,
    pub name: String,
    pub modified_at: Option<u64>,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub metadata: LibraryImageMetadata,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct LibraryImageListing {
    pub items: Vec<LibraryImage>,
    pub is_complete: bool,
}
pub fn ccapi_media_path(host: &str, file_path: &str) -> String {
    format!("ccapi://{host}{file_path}")
}
pub fn ccapi_library_for_host(
    host: &str,
    is_online: bool,
    removable: bool,
) -> MediaLibrary {
    MediaLibrary {
        id: shade_io::camera_library_id(host),
        name: format!("Camera {host}"),
        kind: "camera".into(),
        path: Some(host.to_string()),
        removable,
        readonly: true,
        is_online: Some(is_online),
        is_refreshing: None,
        mode: "browse".into(),
        sync_target: None,
    }
}
pub fn local_library_is_available(path: &Path) -> bool {
    path.is_dir()
}
pub fn unavailable_local_library_error(path: &Path) -> String {
    format!("media library is unavailable: {}", path.display())
}
pub fn require_local_library_path(path: PathBuf) -> crate::Result<PathBuf> {
    if local_library_is_available(&path) {
        return Ok(path);
    }
    Err(unavailable_local_library_error(&path).into())
}
pub fn library_for_directory(path: PathBuf, is_refreshing: bool) -> MediaLibrary {
    let is_online = local_library_is_available(&path);
    let name = path
        .file_name()
        .and_then(|segment| segment.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| path.display().to_string());
    MediaLibrary {
        id: shade_io::local_library_id(&path),
        name,
        kind: "directory".into(),
        path: Some(path.display().to_string()),
        removable: true,
        readonly: false,
        is_online: Some(is_online),
        is_refreshing: Some(is_refreshing && is_online),
        mode: "browse".into(),
        sync_target: None,
    }
}
pub fn library_for_s3(config: &shade_io::S3LibraryConfig) -> MediaLibrary {
    MediaLibrary {
        id: shade_io::s3_library_id(&config.id),
        name: shade_io::display_s3_library_name(config),
        kind: "s3".into(),
        path: Some(shade_io::format_s3_library_detail(config)),
        removable: true,
        readonly: false,
        is_online: None,
        is_refreshing: None,
        mode: "browse".into(),
        sync_target: None,
    }
}
pub fn normalize_upload_file_name(file_name: &str) -> crate::Result<String> {
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        return Err("upload file name cannot be empty".into());
    }
    if trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        return Err(format!("invalid upload file name: {file_name}").into());
    }
    Ok(trimmed.to_string())
}
pub fn s3_upload_object_key(
    config: &shade_io::S3LibraryConfig,
    file_name: &str,
) -> String {
    match config.prefix.as_deref() {
        Some(prefix) => format!("{prefix}/{file_name}"),
        None => file_name.to_string(),
    }
}
pub async fn list_s3_remote_names(
    config: &shade_io::S3LibraryConfig,
) -> crate::Result<std::collections::HashSet<String>> {
    let objects = shade_io::list_s3_objects(config).await?;
    Ok(objects
        .into_iter()
        .filter_map(|entry| {
            Path::new(&entry.key)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .collect())
}
pub fn local_upload_target_path(
    library_root: &Path,
    file_name: &str,
) -> crate::Result<PathBuf> {
    let normalized = normalize_upload_file_name(file_name)?;
    let target_path = library_root.join(&normalized);
    if target_path.exists() {
        return Err(format!(
            "upload destination already exists: {}",
            target_path.display()
        ).into());
    }
    Ok(target_path)
}
pub fn timestamp_suffix_file_name(file_name: &str) -> crate::Result<String> {
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|segment| segment.to_str())
        .ok_or_else(|| format!("invalid upload file name: {file_name}"))?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| crate::Error::Internal(e.to_string()))?
        .as_millis();
    let suffixed = match path.extension().and_then(|segment| segment.to_str()) {
        Some(extension) => format!("{stem}-{timestamp}.{extension}"),
        None => format!("{stem}-{timestamp}"),
    };
    normalize_upload_file_name(&suffixed)
}
pub fn local_upload_target_path_with_conflict_policy(
    library_root: &Path,
    file_name: &str,
    append_timestamp_on_conflict: bool,
) -> crate::Result<PathBuf> {
    match local_upload_target_path(library_root, file_name) {
        Ok(path) => Ok(path),
        Err(crate::Error::Invalid(message))
            if append_timestamp_on_conflict
                && message.starts_with("upload destination already exists: ") =>
        {
            local_upload_target_path(
                library_root,
                &timestamp_suffix_file_name(file_name)?,
            )
        }
        Err(error) => Err(error),
    }
}
pub fn resolve_ccapi_library_host(library_id: &str) -> crate::Result<String> {
    let host = library_id
        .strip_prefix("ccapi:")
        .ok_or_else(|| format!("unknown camera library: {library_id}"))?;
    if host.is_empty() {
        return Err(format!("unknown camera library: {library_id}").into());
    }
    Ok(host.to_string())
}
pub fn collect_images_in_directory(dir: &Path) -> crate::Result<Vec<LibraryImage>> {
    Ok(scan_directory_images(dir)?
        .into_iter()
        .map(|item| LibraryImage {
            name: item.name,
            path: item.path,
            modified_at: item.modified_at,
            fingerprint: None,
            metadata: LibraryImageMetadata {
                has_snapshots: false,
                latest_snapshot_id: None,
                latest_snapshot_created_at: None,
                rating: item.rating,
                tags: Vec::new(),
            },
        })
        .collect())
}
pub async fn list_ccapi_library_images(
    host: &str,
) -> crate::Result<LibraryImageListing> {
    let api = shade_io::ccapi::CCAPI::new(host);
    let storage = api.storage().await.map_err(crate::Error::from)?;
    let mut items = Vec::new();
    for storage in storage.storagelist {
        for file_path in api.files(&storage).await.map_err(crate::Error::from)? {
            let info = match tokio::time::timeout(
                std::time::Duration::from_secs(2),
                api.info(&file_path),
            )
            .await
            {
                Ok(result) => Some(result.map_err(crate::Error::from)?),
                Err(_) => {
                    return Err(format!(
                        "timed out loading CCAPI metadata for {file_path}"
                    ).into())
                }
            };
            let modified_at = info
                .as_ref()
                .map(|value| chrono_like_timestamp_millis(&value.lastmodifieddate))
                .transpose()?
                .flatten();
            let rating = info
                .as_ref()
                .map(|value| shade_io::library_index::normalize_rating(&value.rating))
                .transpose()?
                .flatten();
            items.push(LibraryImage {
                name: picture_display_name(&file_path),
                path: ccapi_media_path(host, &file_path),
                modified_at,
                fingerprint: None,
                metadata: LibraryImageMetadata {
                    has_snapshots: false,
                    latest_snapshot_id: None,
                    latest_snapshot_created_at: None,
                    rating,
                    tags: Vec::new(),
                },
            });
        }
    }
    items.sort_by(|left, right| right.modified_at.cmp(&left.modified_at));
    Ok(LibraryImageListing {
        items,
        is_complete: true,
    })
}
pub fn move_library_identity(
    config: &mut shade_io::AppConfig,
    old_id: &str,
    new_id: &str,
) {
    if old_id == new_id {
        return;
    }
    for library_id in &mut config.library_order {
        if library_id == old_id {
            *library_id = new_id.to_string();
        }
    }
    if let Some(mode) = config.library_modes.remove(old_id) {
        config.library_modes.insert(new_id.to_string(), mode);
    }
    if let Some(target) = config.sync_targets.remove(old_id) {
        config.sync_targets.insert(new_id.to_string(), target);
    }
    for target in config.sync_targets.values_mut() {
        if target == old_id {
            *target = new_id.to_string();
        }
    }
}
pub fn chrono_like_timestamp_millis(value: &str) -> crate::Result<Option<u64>> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let normalized = trimmed.replace(' ', "T");
    let parsed = chrono::DateTime::parse_from_rfc2822(trimmed)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(trimmed))
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(&format!("{normalized}Z")))
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(&normalized))
        .map_err(|e| format!("invalid CCAPI timestamp `{trimmed}`: {e}"))?;
    u64::try_from(parsed.timestamp_millis())
        .map(Some)
        .map_err(|e| crate::Error::Invalid(e.to_string()))
}
pub fn system_time_millis(value: std::time::SystemTime) -> crate::Result<u64> {
    let duration = value
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| crate::Error::Internal(e.to_string()))?;
    u64::try_from(duration.as_millis()).map_err(|e| crate::Error::Invalid(e.to_string()))
}
pub fn local_library_image(item: shade_io::IndexedLibraryImage) -> LibraryImage {
    LibraryImage {
        name: item.name,
        path: item.path,
        modified_at: item.modified_at,
        fingerprint: None,
        metadata: LibraryImageMetadata {
            has_snapshots: false,
            latest_snapshot_id: None,
            latest_snapshot_created_at: None,
            rating: item.rating,
            tags: Vec::new(),
        },
    }
}
impl App {
    pub async fn list_media_libraries(&self) -> crate::Result<Vec<MediaLibrary>> {
        let pictures_dir = &self.paths.pictures_dir;
        let scan_service = &self.library_scan;
        let pictures_online = local_library_is_available(pictures_dir);
        let mut libraries = vec![MediaLibrary {
            id: "pictures".into(),
            name: "Pictures".into(),
            kind: "directory".into(),
            path: Some(pictures_dir.display().to_string()),
            removable: false,
            readonly: false,
            is_online: Some(pictures_online),
            is_refreshing: Some(
                pictures_online && scan_service.is_refreshing("pictures")?,
            ),
            mode: "browse".into(),
            sync_target: None,
        }];
        let mut config = self.load_app_config()?;
        let discovered_peers = self.discovered_peers_by_endpoint().await;
        if shade_io::sync_persisted_peer_names(&mut config, &discovered_peers) {
            self.save_app_config(&config)?;
        }
        let mut configured_camera_hosts = std::collections::HashSet::new();
        for library in &config.libraries {
            match library {
                shade_io::LibraryConfig::Local(config) => {
                    let path = PathBuf::from(&config.path);
                    libraries.push(library_for_directory(
                        path.clone(),
                        local_library_is_available(&path)
                            && scan_service
                                .is_refreshing(&shade_io::local_library_id(&path))?,
                    ));
                }
                shade_io::LibraryConfig::S3(config) => {
                    libraries.push(library_for_s3(config))
                }
                shade_io::LibraryConfig::Camera(config) => {
                    configured_camera_hosts.insert(config.host.clone());
                    libraries.push(ccapi_library_for_host(
                        &config.host,
                        shade_io::ccapi_host_is_online(&config.host).await,
                        true,
                    ));
                }
                shade_io::LibraryConfig::Peer(config) => {
                    let discovered = discovered_peers.get(&config.peer_id);
                    libraries.push(peer_library_for_endpoint(
                        &config.peer_id,
                        discovered
                            .map(|peer| peer.name.as_str())
                            .or(config.name.as_deref())
                            .unwrap_or("Unnamed device"),
                        discovered.is_some(),
                    ));
                }
            }
        }
        for host in self.camera_discovery.snapshot().await {
            if configured_camera_hosts.contains(&host) {
                continue;
            }
            libraries.push(ccapi_library_for_host(&host, true, false));
        }
        let mut result = ordered_library_entries(libraries, &config.library_order);
        for lib in &mut result {
            if let Some(mode) = config.library_modes.get(&lib.id) {
                lib.mode = match mode {
                    shade_io::LibraryMode::Browse => "browse".into(),
                    shade_io::LibraryMode::Sync => "sync".into(),
                };
            }
            if let Some(target) = config.sync_targets.get(&lib.id) {
                lib.sync_target = Some(target.clone());
            }
        }
        Ok(result)
    }
    pub fn set_library_mode(
        &self,
        library_id: String,
        mode: &str,
        sync_target: Option<String>,
    ) -> crate::Result<()> {
        let library_mode = match mode {
            "browse" => shade_io::LibraryMode::Browse,
            "sync" => shade_io::LibraryMode::Sync,
            other => return Err(format!("invalid library mode: {other}").into()),
        };
        let mut config = self.load_app_config()?;
        config
            .library_modes
            .insert(library_id.clone(), library_mode);
        match sync_target {
            Some(target) => {
                config.sync_targets.insert(library_id, target);
            }
            None => {
                config.sync_targets.remove(&library_id);
            }
        }
        self.save_app_config(&config)?;
        self.wake_library_sync();
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(())
    }
    pub fn resolve_desktop_library_path(
        &self,
        library_id: &str,
    ) -> crate::Result<PathBuf> {
        if library_id == "pictures" {
            return Ok(self.paths.pictures_dir.clone());
        }
        for library in self.load_app_config()?.libraries {
            if let shade_io::LibraryConfig::Local(config) = library {
                let path = PathBuf::from(&config.path);
                if shade_io::local_library_id(&path) == library_id {
                    return Ok(path);
                }
            }
        }
        Err(format!("unknown media library: {library_id}").into())
    }
    pub fn local_library_roots(&self) -> crate::Result<Vec<(String, PathBuf)>> {
        let mut roots = vec![("pictures".to_string(), self.paths.pictures_dir.clone())];
        for library in self.load_app_config()?.libraries {
            if let shade_io::LibraryConfig::Local(config) = library {
                let path = PathBuf::from(config.path);
                roots.push((shade_io::local_library_id(&path), path));
            }
        }
        Ok(roots)
    }
    pub fn resolve_local_library_item(
        &self,
        path: &str,
    ) -> crate::Result<(String, PathBuf)> {
        let item_path = PathBuf::from(path);
        if !item_path.is_file() {
            return Err(format!("media item path is not a file: {path}").into());
        }
        let canonical_item_path =
            std::fs::canonicalize(&item_path).map_err(crate::Error::from)?;
        for (library_id, root) in self.local_library_roots()? {
            if !local_library_is_available(&root) {
                continue;
            }
            let canonical_root =
                std::fs::canonicalize(&root).map_err(crate::Error::from)?;
            if canonical_item_path.starts_with(&canonical_root) {
                return Ok((library_id, canonical_item_path));
            }
        }
        Err(format!("media item is not part of a local library: {path}").into())
    }
    pub fn resolve_s3_library_config(
        &self,
        library_id: &str,
    ) -> crate::Result<shade_io::S3LibraryConfig> {
        let source_id = shade_io::resolve_s3_source_id_from_library_id(library_id)?;
        for library in self.load_app_config()?.libraries {
            if let shade_io::LibraryConfig::S3(config) = library {
                if config.id == source_id {
                    return Ok(config);
                }
            }
        }
        Err(format!("unknown S3 media library: {library_id}").into())
    }
    pub fn resolve_s3_library_for_media_path(
        &self,
        picture_id: &str,
    ) -> crate::Result<(shade_io::S3LibraryConfig, String)> {
        let (source_id, key) = shade_io::parse_s3_media_path(picture_id)?;
        Ok((
            self.resolve_s3_library_config(&shade_io::s3_library_id(source_id))?,
            key.to_string(),
        ))
    }
    /// Fill fingerprints, latest-snapshot info and tags from the library db.
    pub async fn enrich_listing_metadata(
        &self,
        listing: &mut LibraryImageListing,
    ) -> crate::Result<()> {
        let mut snapshot_ids: HashMap<String, String> = HashMap::new();
        let mut snapshot_created_ats: HashMap<String, i64> = HashMap::new();
        let mut fingerprints_by_source: HashMap<String, String> = HashMap::new();
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT i.source_name, i.fingerprint, ev.id, ev.created_at
                 FROM images i
                 JOIN edit_versions ev ON ev.fingerprint = i.fingerprint
                 WHERE i.source_name IS NOT NULL
                 AND ev.created_at = (
                     SELECT MAX(ev2.created_at)
                     FROM edit_versions ev2
                     JOIN images i2 ON i2.fingerprint = ev2.fingerprint
                     WHERE i2.source_name = i.source_name
                 )",
                (),
            )
            .await
            .map_err(crate::Error::from)?;
        while let Some(row) = rows.next().await.map_err(crate::Error::from)? {
            let source_name = row.get::<String>(0).map_err(crate::Error::from)?;
            let fingerprint = row.get::<String>(1).map_err(crate::Error::from)?;
            let id = row.get::<String>(2).map_err(crate::Error::from)?;
            let created_at = row.get::<i64>(3).map_err(crate::Error::from)?;
            fingerprints_by_source.insert(source_name.clone(), fingerprint);
            snapshot_ids.insert(source_name.clone(), id);
            snapshot_created_ats.insert(source_name, created_at);
        }
        if listing
            .items
            .iter()
            .any(|item| !fingerprints_by_source.contains_key(&item.path))
        {
            let mut hash_rows = conn
                .query(
                    "SELECT source_name, fingerprint
                     FROM images
                     WHERE source_name IS NOT NULL",
                    (),
                )
                .await
                .map_err(crate::Error::from)?;
            while let Some(row) = hash_rows.next().await.map_err(crate::Error::from)? {
                let source_name = row.get::<String>(0).map_err(crate::Error::from)?;
                let fingerprint = row.get::<String>(1).map_err(crate::Error::from)?;
                fingerprints_by_source
                    .entry(source_name)
                    .or_insert(fingerprint);
            }
        }
        let tags = shade_io::media_metadata::load_media_tags_map(
            &conn,
            &listing
                .items
                .iter()
                .filter_map(|item| fingerprints_by_source.get(&item.path).cloned())
                .collect::<Vec<_>>(),
        )
        .await?;
        for item in &mut listing.items {
            item.fingerprint = fingerprints_by_source.get(&item.path).cloned();
            item.metadata.latest_snapshot_id = snapshot_ids.get(&item.path).cloned();
            item.metadata.latest_snapshot_created_at =
                snapshot_created_ats.get(&item.path).copied();
            item.metadata.has_snapshots = item.metadata.latest_snapshot_id.is_some();
            item.metadata.tags = item
                .fingerprint
                .as_ref()
                .and_then(|fingerprint| tags.get(fingerprint))
                .cloned()
                .unwrap_or_default();
        }
        Ok(())
    }
    pub async fn build_library_listing(
        &self,
        library_id: &str,
    ) -> crate::Result<LibraryImageListing> {
        if library_id.starts_with("ccapi:") {
            return list_ccapi_library_images(&resolve_ccapi_library_host(library_id)?)
                .await;
        }
        let snapshot = if shade_io::is_s3_library_id(library_id) {
            let snapshot = self
                .s3_library_scan
                .snapshot_for_library(&self.resolve_s3_library_config(library_id)?)
                .await?;
            (snapshot.items, snapshot.is_complete)
        } else {
            let library_path = require_local_library_path(
                self.resolve_desktop_library_path(library_id)?,
            )?;
            let snapshot = self
                .library_scan
                .snapshot_for_library(library_id, library_path)
                .await?;
            (snapshot.items, snapshot.is_complete)
        };
        Ok(LibraryImageListing {
            items: snapshot.0.into_iter().map(local_library_image).collect(),
            is_complete: snapshot.1,
        })
    }
    /// Listing of a library with metadata filled in.
    pub async fn list_library_images(
        &self,
        library_id: &str,
    ) -> crate::Result<LibraryImageListing> {
        let mut listing = self.build_library_listing(library_id).await?;
        self.enrich_listing_metadata(&mut listing).await?;
        Ok(listing)
    }
    pub async fn refresh_library_index(&self, library_id: &str) -> crate::Result<()> {
        if library_id.starts_with("ccapi:") {
            return Err(format!(
                "library indexing is not supported for camera libraries: {library_id}"
            ).into());
        }
        if shade_io::is_s3_library_id(library_id) {
            self.s3_library_scan
                .refresh_library(&self.resolve_s3_library_config(library_id)?)
                .await?;
        } else {
            let library_path = require_local_library_path(
                self.resolve_desktop_library_path(library_id)?,
            )?;
            self.library_scan
                .refresh_library(library_id, library_path)
                .await?;
        }
        self.enqueue_existing_thumbnails_for_tagging().await?;
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(())
    }
    pub fn emit_library_upserted(&self, library: MediaLibrary) -> MediaLibrary {
        self.emit(AppEvent::MediaLibraryUpserted {
            library: library.clone(),
        });
        self.emit(AppEvent::MediaLibrariesChanged);
        library
    }
    pub async fn add_media_library(&self, path: &str) -> crate::Result<MediaLibrary> {
        let canonical =
            std::fs::canonicalize(Path::new(path)).map_err(crate::Error::from)?;
        if !canonical.is_dir() {
            return Err(format!("not a directory: {}", canonical.display()).into());
        }
        let mut config = self.load_app_config()?;
        let canonical_string = canonical
            .to_str()
            .ok_or_else(|| format!("non-utf8 path: {}", canonical.display()))?
            .to_string();
        shade_io::upsert_library_config(
            &mut config.libraries,
            shade_io::LibraryConfig::Local(shade_io::LocalLibraryConfig {
                path: canonical_string,
            }),
        );
        let library = library_for_directory(canonical.clone(), true);
        shade_io::append_library_order_id(&mut config.library_order, library.id.clone());
        self.save_app_config(&config)?;
        self.library_scan
            .refresh_library(&library.id, canonical)
            .await?;
        Ok(self.emit_library_upserted(library))
    }
    pub async fn add_s3_media_library(
        &self,
        params: shade_io::AddS3LibraryParams,
    ) -> crate::Result<MediaLibrary> {
        let library = shade_io::normalize_s3_library_input(params)?;
        let mut config = self.load_app_config()?;
        let persisted_library = library_for_s3(&library);
        shade_io::upsert_library_config(
            &mut config.libraries,
            shade_io::LibraryConfig::S3(library.clone()),
        );
        shade_io::append_library_order_id(
            &mut config.library_order,
            persisted_library.id.clone(),
        );
        self.save_app_config(&config)?;
        self.s3_library_scan.refresh_library(&library).await?;
        Ok(self.emit_library_upserted(persisted_library))
    }
    pub fn get_s3_media_library(
        &self,
        library_id: &str,
    ) -> crate::Result<shade_io::AddS3LibraryParams> {
        let library = self.resolve_s3_library_config(library_id)?;
        Ok(shade_io::AddS3LibraryParams {
            name: library.name,
            endpoint: library.endpoint,
            bucket: library.bucket,
            region: library.region,
            access_key_id: library.access_key_id,
            secret_access_key: library.secret_access_key,
            prefix: library.prefix,
        })
    }
    pub async fn update_s3_media_library(
        &self,
        library_id: &str,
        params: shade_io::AddS3LibraryParams,
    ) -> crate::Result<MediaLibrary> {
        self.resolve_s3_library_config(library_id)?;
        let updated = shade_io::normalize_s3_library_input(params)?;
        let updated_library_id = shade_io::s3_library_id(&updated.id);
        let mut config = self.load_app_config()?;
        if updated_library_id != library_id
            && config
                .libraries
                .iter()
                .any(|library| shade_io::library_config_id(library) == updated_library_id)
        {
            return Err(format!(
                "another media library already uses this S3 source: {updated_library_id}"
            ).into());
        }
        config
            .libraries
            .retain(|library| shade_io::library_config_id(library) != library_id);
        config
            .libraries
            .push(shade_io::LibraryConfig::S3(updated.clone()));
        move_library_identity(&mut config, library_id, &updated_library_id);
        shade_io::normalize_library_order(&mut config.library_order, &config.libraries);
        self.save_app_config(&config)?;
        if updated_library_id != library_id {
            shade_io::delete_persisted_library_index(&self.library_index_db, library_id)
                .await?;
            self.s3_library_scan.remove_library(library_id)?;
        }
        self.s3_library_scan.refresh_library(&updated).await?;
        Ok(self.emit_library_upserted(library_for_s3(&updated)))
    }
    /// Write `bytes` into a local library (exclusive create, then reindex) or
    /// upload them to an S3 library. Returns the media path of the new item.
    pub async fn write_library_file(
        &self,
        library_id: &str,
        file_name: &str,
        bytes: &[u8],
        modified_at: Option<u64>,
        append_timestamp_on_conflict: bool,
    ) -> crate::Result<String> {
        if shade_io::is_s3_library_id(library_id) {
            let config = self.resolve_s3_library_config(library_id)?;
            let key = s3_upload_object_key(&config, file_name);
            shade_io::put_s3_object_bytes_with_atime(&config, &key, bytes, modified_at)
                .await?;
            return Ok(shade_io::media_path_for_s3_object(&config.id, &key));
        }
        let library_root =
            require_local_library_path(self.resolve_desktop_library_path(library_id)?)?;
        let target_path = local_upload_target_path_with_conflict_policy(
            &library_root,
            file_name,
            append_timestamp_on_conflict,
        )?;
        let mut file = std::fs::File::options()
            .create_new(true)
            .write(true)
            .open(&target_path)
            .map_err(crate::Error::from)?;
        if let Err(error) = file.write_all(bytes) {
            let _ = std::fs::remove_file(&target_path);
            return Err(error.into());
        }
        self.library_scan
            .refresh_library(library_id, library_root)
            .await?;
        Ok(target_path.to_string_lossy().into_owned())
    }
    pub async fn upload_media_library_file(
        &self,
        library_id: &str,
        file_name: &str,
        bytes: Vec<u8>,
        modified_at: Option<u64>,
        append_timestamp_on_conflict: bool,
    ) -> crate::Result<String> {
        if bytes.is_empty() {
            return Err(format!("upload file is empty: {file_name}").into());
        }
        let file_name = normalize_upload_file_name(file_name)?;
        if !shade_io::is_supported_library_image(Path::new(&file_name)) {
            return Err(format!("unsupported image upload: {file_name}").into());
        }
        let path = self
            .write_library_file(
                library_id,
                &file_name,
                &bytes,
                modified_at,
                append_timestamp_on_conflict,
            )
            .await?;
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(path)
    }
    pub async fn upload_media_library_url(
        &self,
        library_id: &str,
        url: &str,
        file_name: &str,
    ) -> crate::Result<String> {
        let (bytes, _content_type) = shade_io::fetch_url_bytes(url).await?;
        if bytes.is_empty() {
            return Err(format!("fetched image is empty: {url}").into());
        }
        let file_name = normalize_upload_file_name(file_name)?;
        if !shade_io::is_supported_library_image(Path::new(&file_name)) {
            return Err(format!("unsupported image upload: {file_name}").into());
        }
        let path = self
            .write_library_file(library_id, &file_name, &bytes, None, true)
            .await?;
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(path)
    }
    pub async fn upload_media_library_path(
        &self,
        library_id: &str,
        path: &str,
    ) -> crate::Result<String> {
        let file_path = PathBuf::from(path);
        if !file_path.is_file() {
            return Err(format!("upload path is not a file: {path}").into());
        }
        if !shade_io::is_supported_library_image(&file_path) {
            return Err(format!("unsupported image upload: {path}").into());
        }
        let file_name = file_path
            .file_name()
            .and_then(|segment| segment.to_str())
            .ok_or_else(|| format!("invalid upload path: {path}"))?;
        let bytes = std::fs::read(&file_path).map_err(crate::Error::from)?;
        if bytes.is_empty() {
            return Err(format!("upload file is empty: {path}").into());
        }
        let uploaded = if shade_io::is_s3_library_id(library_id) {
            let config = self.resolve_s3_library_config(library_id)?;
            let modified_at = file_path
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .map(system_time_millis)
                .transpose()?;
            let key = s3_upload_object_key(&config, &normalize_upload_file_name(file_name)?);
            shade_io::put_s3_object_bytes_with_atime(&config, &key, &bytes, modified_at)
                .await?;
            shade_io::media_path_for_s3_object(&config.id, &key)
        } else {
            let library_root = require_local_library_path(
                self.resolve_desktop_library_path(library_id)?,
            )?;
            let target_path = local_upload_target_path(&library_root, file_name)?;
            std::fs::copy(&file_path, &target_path).map_err(crate::Error::from)?;
            self.library_scan
                .refresh_library(library_id, library_root)
                .await?;
            target_path.to_string_lossy().into_owned()
        };
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(uploaded)
    }
    /// Copy a media item into another library by reading its original bytes
    /// (S3 download or local read) and re-uploading them to the target. Works
    /// for remote (`s3://`) sources, which have no local file.
    pub async fn copy_media_to_library(
        &self,
        target_library_id: &str,
        source_path: &str,
        file_name: &str,
    ) -> crate::Result<String> {
        let bytes = if source_path.starts_with("s3://") {
            self.load_s3_image(source_path).await?
        } else if source_path.starts_with("ccapi://") {
            return Err("camera items cannot be copied between libraries".into());
        } else {
            std::fs::read(source_path).map_err(crate::Error::from)?
        };
        self.upload_media_library_file(target_library_id, file_name, bytes, None, true)
            .await
    }
    pub async fn delete_media_library_item(&self, path: &str) -> crate::Result<()> {
        let library_id = if path.starts_with("s3://") {
            let (source_id, key) = shade_io::parse_s3_media_path(path)?;
            let library_id = shade_io::s3_library_id(source_id);
            let config = self.resolve_s3_library_config(&library_id)?;
            shade_io::delete_s3_object(&config, key).await?;
            self.s3_library_scan.remove_item(&library_id, path).await?;
            library_id
        } else {
            let (library_id, canonical_item_path) =
                self.resolve_local_library_item(path)?;
            require_local_library_path(self.resolve_desktop_library_path(&library_id)?)?;
            std::fs::remove_file(&canonical_item_path)
                .map_err(crate::Error::from)?;
            self.library_scan.remove_item(&library_id, path).await?;
            library_id
        };
        self.emit(AppEvent::LibraryScanComplete { library_id });
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(())
    }
    pub async fn remove_media_library(&self, id: &str) -> crate::Result<()> {
        if id == "pictures" || id == "photos" {
            return Err(format!("media library is not removable: {id}").into());
        }
        let mut config = self.load_app_config()?;
        let Some(removed) = config
            .libraries
            .iter()
            .find(|library| shade_io::library_config_id(library) == id)
            .cloned()
        else {
            return Err(format!("unknown media library: {id}").into());
        };
        config
            .libraries
            .retain(|library| shade_io::library_config_id(library) != id);
        shade_io::remove_library_order_id(&mut config.library_order, id);
        self.save_app_config(&config)?;
        match removed {
            shade_io::LibraryConfig::Local(_) => {
                shade_io::delete_persisted_library_index(&self.library_index_db, id)
                    .await?;
                self.library_scan.remove_library(id)?;
            }
            shade_io::LibraryConfig::S3(_) => {
                shade_io::delete_persisted_library_index(&self.library_index_db, id)
                    .await?;
                self.s3_library_scan.remove_library(id)?;
            }
            shade_io::LibraryConfig::Peer(_) => {
                shade_io::delete_persisted_library_index(&self.library_index_db, id)
                    .await?;
            }
            shade_io::LibraryConfig::Camera(_) => {}
        }
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(())
    }
}
