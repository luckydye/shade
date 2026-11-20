use crate::native::app::App;
use crate::native::events::AppEvent;
use crate::native::media_libraries::collect_images_in_directory;
use shade_io::{load_image_bytes, picture_display_name};

pub fn object_key_file_name(key: &str) -> String {
    key.rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(key)
        .to_string()
}
/// Canonical synthetic path for a peer thumbnail. Used by BOTH the on-demand
/// `shade://thumb/peer/...` handler and the bulk sync so their thumbnail-cache
/// keys are identical. The optional `#<modified_at>` suffix invalidates the
/// cache when the peer's image changes — `load_thumbnail_bytes` strips it before
/// the network call but keeps it in the cache key (peer:// has no fs mtime to
/// derive it from, the way local files do).
pub fn peer_thumbnail_cache_path(
    peer_id: &str,
    picture_id: &str,
    modified_at: Option<u64>,
) -> String {
    let base = shade_io::peer_media_path(peer_id, picture_id);
    match modified_at {
        Some(ms) => format!("{base}#{ms}"),
        None => base,
    }
}
pub async fn load_camera_image(host: &str, file_path: &str) -> Result<Vec<u8>, String> {
    shade_io::ccapi::CCAPI::new(host)
        .original(file_path)
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(|error| error.to_string())
}

impl App {
    pub async fn load_camera_thumbnail(
        &self,
        host: &str,
        file_path: &str,
    ) -> Result<Vec<u8>, String> {
        let _permit = self.camera_thumbnails.acquire(host).await?;
        shade_io::ccapi::CCAPI::new(host)
            .thumbnail(file_path)
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|error| error.to_string())
    }
    pub async fn load_s3_thumbnail(&self, picture_id: &str) -> Result<Vec<u8>, String> {
        let (config, key) = self.resolve_s3_library_for_media_path(picture_id)?;
        let sync_dir = self
            .paths
            .library_sync_dir(&shade_io::s3_library_id(&config.id))?;
        let local_path = sync_dir.join(object_key_file_name(&key));
        let bytes = if local_path.is_file() {
            std::fs::read(&local_path).map_err(|e| e.to_string())?
        } else {
            // Defer the network fetch behind an active reindex: thumbnails are
            // best-effort, so queuing them until the scan finishes keeps the
            // reindex from being throttled by a flood of thumbnail requests.
            shade_io::wait_for_s3_scans_idle().await;
            shade_io::get_s3_object_bytes(&config, &key).await?
        };
        let key_display = picture_display_name(&key);
        let picture_id_owned = picture_id.to_string();
        tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
            let (pixels, width, height) = load_image_bytes(&bytes, Some(&key_display))
                .map_err(|error| error.to_string())?;
            let image =
                image::RgbaImage::from_raw(width, height, pixels).ok_or_else(|| {
                    format!("failed to decode S3 image for thumbnail: {picture_id_owned}")
                })?;
            let thumbnail = image::DynamicImage::ImageRgba8(image).thumbnail(320, 320);
            let mut jpeg = Vec::new();
            thumbnail
                .write_to(
                    &mut std::io::Cursor::new(&mut jpeg),
                    image::ImageFormat::Jpeg,
                )
                .map_err(|error| error.to_string())?;
            Ok(jpeg)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    pub async fn load_peer_thumbnail(&self, peer_path: &str) -> Result<Vec<u8>, String> {
        let (peer_id, picture_id) = shade_io::parse_peer_media_path(peer_path)?;
        self.require_peer_online(peer_id).await?;
        self.require_p2p()?
            .get_peer_thumbnail(peer_id, picture_id)
            .await
            .map_err(|error| error.to_string())
    }
    /// Original bytes of an `s3://` item, preferring the local sync mirror.
    pub async fn load_s3_image(&self, path: &str) -> Result<Vec<u8>, String> {
        let (source_id, key) =
            shade_io::parse_s3_media_path(path).map_err(|e| e.to_string())?;
        let library_id = shade_io::s3_library_id(source_id);
        let local_path = self
            .paths
            .library_sync_dir(&library_id)?
            .join(object_key_file_name(key));
        if local_path.is_file() {
            return std::fs::read(&local_path).map_err(|e| e.to_string());
        }
        let config = self.resolve_s3_library_config(&library_id)?;
        shade_io::get_s3_object_bytes(&config, key).await
    }
    /// Decode any supported source (local path, `ccapi://`, `s3://`). With
    /// `report_phase`, emits `ImageOpenPhase { "processing" }` once remote
    /// bytes have arrived.
    pub async fn open_source_image(
        &self,
        path: &str,
        report_phase: bool,
    ) -> Result<shade_io::OpenedImage, String> {
        if path.starts_with("peer://") {
            let bytes = self.load_peer_media_bytes(path).await?;
            let source_name = crate::media::media_source_name(path).to_owned();
            return tokio::task::spawn_blocking(move || {
                let (image, info) =
                    shade_io::decode_image_bytes_with_info(&bytes, Some(&source_name))?;
                Ok(shade_io::OpenedImage {
                    fingerprint: shade_io::fingerprint_from_bytes(&bytes).to_hex(),
                    source_name: Some(source_name),
                    image,
                    info,
                })
            })
            .await
            .map_err(|e| e.to_string())?;
        }
        if !path.starts_with("ccapi://") && !path.starts_with("s3://") {
            let path = path.to_string();
            return tokio::task::spawn_blocking(move || {
                shade_io::open_local_image(&path)
            })
            .await
            .map_err(|e| e.to_string())?;
        }
        shade_io::open_image(
            path,
            |host, file_path| async move { load_camera_image(&host, &file_path).await },
            |s3_path| async move {
                let bytes = self.load_s3_image(&s3_path).await?;
                if report_phase {
                    self.emit(AppEvent::ImageOpenPhase {
                        phase: "processing".to_string(),
                    });
                }
                Ok(bytes)
            },
        )
        .await
    }
    /// Encoded bytes of a paired peer's picture (`peer://<peer>/<id>`).
    pub async fn load_peer_media_bytes(&self, path: &str) -> Result<Vec<u8>, String> {
        let (peer_id, picture_id) = shade_io::parse_peer_media_path(path)?;
        self.require_peer_online(peer_id).await?;
        self.require_p2p()?
            .get_peer_image_bytes(peer_id, picture_id)
            .await
            .map_err(|error| error.to_string())
    }
    pub async fn load_thumbnail_bytes(
        &self,
        picture_id: &str,
    ) -> Result<Vec<u8>, String> {
        // The picture_id may contain a #modified_at or #snapshot:<id> suffix for cache busting.
        // Strip it for the actual load path, keep the original for the cache key.
        let load_path = picture_id.split_once('#').map_or(picture_id, |(p, _)| p);
        let cache = &self.thumbnail_cache;
        let cache_key = if picture_id.contains("#snapshot:") {
            // Include edit version created_at so in-place edits invalidate the cache.
            match self.latest_snapshot_created_at(load_path).await {
                Some(created_at) => format!(
                    "{}#ev_{created_at}",
                    shade_io::thumbnail_cache_key(picture_id)
                ),
                None => shade_io::thumbnail_cache_key(picture_id),
            }
        } else {
            shade_io::thumbnail_cache_key(picture_id)
        };
        if let Ok(Some((cached_fingerprint, cached_bytes))) = cache.get(&cache_key).await
        {
            if let Some(fingerprint) = cached_fingerprint.as_deref() {
                self.register_image_source(fingerprint, Some(load_path))
                    .await?;
                return Ok(cached_bytes);
            }
            let is_local_path = !load_path.starts_with("ccapi://")
                && !load_path.starts_with("s3://")
                && !load_path.starts_with("peer://");
            if !is_local_path {
                return Ok(cached_bytes);
            }
        }
        // Cache miss: this request will actually generate a thumbnail (render an
        // edit, hit the local queue, or fetch from S3). Surface it in the thumbnail
        // progress panel until the work — or its error/cancellation — completes.
        let _thumbnail_progress = self.thumbnail_progress.begin();
        if let Some((bytes, fingerprint)) =
            self.render_snapshot_thumbnail_bytes(load_path).await?
        {
            self.register_image_source(&fingerprint, Some(load_path))
                .await?;
            cache.put(&cache_key, Some(&fingerprint), &bytes).await?;
            return Ok(bytes);
        }
        let thumbnail = shade_io::load_thumbnail_bytes(
            load_path,
            self.thumbnail_raw_queue.as_ref(),
            |host, file_path| async move {
                self.load_camera_thumbnail(&host, &file_path).await
            },
            |s3_path| async move { self.load_s3_thumbnail(&s3_path).await },
            |peer_path| async move { self.load_peer_thumbnail(&peer_path).await },
        )
        .await?;
        if let Some(fingerprint) = thumbnail.fingerprint.as_deref() {
            self.register_image_source(fingerprint, Some(load_path))
                .await?;
        }
        cache
            .put(
                &cache_key,
                thumbnail.fingerprint.as_deref(),
                &thumbnail.bytes,
            )
            .await?;
        if let Some(fingerprint) = thumbnail.fingerprint.clone() {
            self.import_xmp_rating(picture_id, &fingerprint).await;
            self.tagging.enqueue(shade_io::ThumbnailCacheEntry {
                picture_id: cache_key,
                fingerprint,
                data: thumbnail.bytes.clone(),
            })?;
        }
        Ok(thumbnail.bytes)
    }
    pub async fn load_picture_bytes(&self, picture_id: &str) -> Result<Vec<u8>, String> {
        shade_io::load_picture_bytes(
            picture_id,
            |host, file_path| async move { load_camera_image(&host, &file_path).await },
            |s3_path| async move { self.load_s3_image(&s3_path).await },
        )
        .await
    }
    /// Original bytes of any grid item: local file, `s3://`, `ccapi://` or peer picture.
    pub async fn load_media_bytes(&self, item: &crate::media::MediaItem) -> Result<Vec<u8>, String> {
        match &item.peer {
            Some(peer) => self.get_peer_image_bytes(&peer.peer_id, &peer.id).await,
            None => self.load_picture_bytes(&item.path).await,
        }
    }
    /// Images of the built-in pictures library, as shared with peers.
    pub fn load_picture_entries(
        &self,
    ) -> Result<Vec<shade_io::p2p::SharedPicture>, String> {
        Ok(collect_images_in_directory(&self.paths.pictures_dir)?
            .into_iter()
            .map(|picture| shade_io::p2p::SharedPicture {
                name: picture.name,
                id: picture.path,
                modified_at: picture.modified_at,
            })
            .collect())
    }
}
