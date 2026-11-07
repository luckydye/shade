use crate::editor::{LayerInfoResponse, PersistedLayerData};
use crate::native::app::App;
use crate::native::events::{AppEvent, PairingRequest};
use crate::native::image_loaders::peer_thumbnail_cache_path;
use crate::native::media_libraries::MediaLibrary;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

#[derive(Serialize, Debug)]
pub struct PeerPictureInfo {
    pub id: String,
    pub name: String,
    pub modified_at: Option<u64>,
    pub has_snapshots: bool,
    pub latest_snapshot_id: Option<String>,
}
#[derive(Serialize, Debug)]
pub struct SyncPeerSnapshotsResult {
    pub synced_ids: Vec<String>,
}
#[derive(Serialize, Debug)]
pub struct SyncPeerThumbnailsResult {
    pub thumbnails_synced: usize,
    pub snapshots_synced: usize,
}
#[derive(Serialize, Debug)]
pub struct ApplyPeerMetadataResult {
    pub ratings_updated: u32,
    pub tags_added: u32,
}

pub fn peer_library_for_endpoint(
    peer_endpoint_id: &str,
    name: &str,
    is_online: bool,
) -> MediaLibrary {
    MediaLibrary {
        id: shade_io::peer_library_id(peer_endpoint_id),
        name: name.to_owned(),
        kind: "peer".into(),
        path: Some(peer_endpoint_id.to_owned()),
        removable: true,
        readonly: true,
        is_online: Some(is_online),
        is_refreshing: None,
        mode: "browse".into(),
        sync_target: None,
    }
}

impl App {
    pub async fn sync_peer_snapshots_for_fingerprint(
        &self,
        peer_endpoint_id: &str,
        fingerprint: &str,
        p2p: &shade_io::p2p::LocalPeerDiscovery,
        source_name: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let peer_snapshots = p2p
            .list_peer_snapshots(peer_endpoint_id, fingerprint)
            .await
            .map_err(|e| e.to_string())?;
        if peer_snapshots.is_empty() {
            return Ok(Vec::new());
        }

        let local_ids = {
            let conn = self.library_db_conn().await;
            let mut rows = conn
                .query(
                    "SELECT id FROM edit_versions WHERE fingerprint = ?1",
                    [fingerprint],
                )
                .await
                .map_err(|e| e.to_string())?;
            let mut ids = std::collections::HashSet::new();
            while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
                if let Ok(id) = row.get::<String>(0) {
                    ids.insert(id);
                }
            }
            ids
        };

        let mut synced_ids = Vec::new();
        for snap in peer_snapshots {
            if local_ids.contains(&snap.id) {
                if let Some(source_name) = source_name {
                    let conn = self.library_db_conn().await;
                    conn.execute(
                        "UPDATE images SET source_name = ?1 WHERE fingerprint = ?2",
                        libsql::params![source_name, fingerprint],
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                }
                continue;
            }
            let data_bytes = match p2p
                .get_peer_snapshot_data(peer_endpoint_id, &snap.id)
                .await
            {
                Ok(b) => b,
                Err(e) => {
                    log::warn!("failed to fetch snapshot {} from peer: {}", snap.id, e);
                    continue;
                }
            };
            let layers_json = match String::from_utf8(data_bytes) {
                Ok(j) => j,
                Err(e) => {
                    log::warn!("invalid UTF-8 in snapshot {} from peer: {}", snap.id, e);
                    continue;
                }
            };
            let data: PersistedLayerData = match serde_json::from_str(&layers_json) {
                Ok(d) => d,
                Err(e) => {
                    log::warn!("invalid JSON in snapshot {} from peer: {}", snap.id, e);
                    continue;
                }
            };
            if let Err(e) = self
                .persist_snapshot(
                    fingerprint,
                    source_name,
                    Some(&snap.id),
                    Some(peer_endpoint_id),
                    &data,
                )
                .await
            {
                log::warn!("failed to insert snapshot {} from peer: {}", snap.id, e);
                continue;
            }
            synced_ids.push(snap.id);
        }

        Ok(synced_ids)
    }
    pub async fn sync_snapshots_from_all_peers_for_fingerprint(
        &self,
        p2p: &shade_io::p2p::LocalPeerDiscovery,
        fingerprint: &str,
    ) -> Result<Vec<String>, String> {
        let mut synced_ids = Vec::new();
        for peer in p2p.snapshot().await.peers {
            synced_ids.extend(
                self.sync_peer_snapshots_for_fingerprint(
                    &peer.endpoint_id,
                    fingerprint,
                    p2p,
                    None,
                )
                .await?,
            );
        }
        Ok(synced_ids)
    }
    pub async fn discovered_peers_by_endpoint(
        &self,
    ) -> HashMap<String, shade_io::p2p::LocalPeer> {
        let Some(p2p) = self.p2p.get() else {
            return HashMap::new();
        };
        p2p.snapshot()
            .await
            .peers
            .into_iter()
            .map(|peer| (peer.endpoint_id.clone(), peer))
            .collect()
    }
    pub async fn get_local_peer_discovery_snapshot(
        &self,
    ) -> Result<shade_io::p2p::LocalPeerDiscoverySnapshot, String> {
        Ok(self.require_p2p()?.snapshot().await)
    }
    /// Ask the host to confirm, then persist the pairing. Errors when denied.
    pub async fn confirm_and_pair_peer(
        &self,
        peer_endpoint_id: &str,
        request: PairingRequest,
    ) -> Result<(), String> {
        if self.is_peer_paired(peer_endpoint_id)? {
            return Ok(());
        }
        let _guard = self.pairing_lock.lock().await;
        if self.is_peer_paired(peer_endpoint_id)? {
            return Ok(());
        }
        let denied = match request {
            PairingRequest::Outbound { .. } => "peer pairing denied",
            PairingRequest::Inbound { .. } => "peer access denied",
        };
        let host = self.host.clone();
        let allow =
            tokio::task::spawn_blocking(move || host.confirm_peer_pairing(request))
                .await
                .map_err(|error| error.to_string())?;
        if !allow {
            return Err(denied.to_string());
        }
        let discovered_peer_name = self
            .discovered_peers_by_endpoint()
            .await
            .remove(peer_endpoint_id)
            .map(|peer| peer.name);
        self.pair_peer(peer_endpoint_id, discovered_peer_name.as_deref())
    }
    pub async fn pair_peer_device(&self, peer_endpoint_id: String) -> Result<(), String> {
        self.confirm_and_pair_peer(
            &peer_endpoint_id,
            PairingRequest::Outbound {
                peer_endpoint_id: peer_endpoint_id.clone(),
            },
        )
        .await?;
        // The pairing path emits PeerPaired when it pairs; emit unconditionally
        // here too so outbound pairing is visible to subscribers uniformly.
        self.emit(AppEvent::PeerPaired {
            peer_id: peer_endpoint_id,
            name: String::new(),
        });
        Ok(())
    }
    pub async fn list_peer_pictures(
        &self,
        peer_endpoint_id: &str,
    ) -> Result<Vec<PeerPictureInfo>, String> {
        let pictures = self
            .require_p2p()?
            .list_peer_pictures(peer_endpoint_id)
            .await
            .map_err(|error| error.to_string())?;
        let snapshot_ids = self.snapshot_ids_by_source_name().await?;
        Ok(pictures
            .into_iter()
            .map(|picture| {
                let latest_snapshot_id = snapshot_ids.get(&picture.id).cloned();
                PeerPictureInfo {
                    id: picture.id,
                    name: picture.name,
                    modified_at: picture.modified_at,
                    has_snapshots: latest_snapshot_id.is_some(),
                    latest_snapshot_id,
                }
            })
            .collect())
    }
    pub async fn get_peer_image_bytes(
        &self,
        peer_endpoint_id: &str,
        picture_id: &str,
    ) -> Result<Vec<u8>, String> {
        self.require_p2p()?
            .get_peer_image_bytes(peer_endpoint_id, picture_id)
            .await
            .map_err(|error| error.to_string())
    }
    /// Update local awareness state (what image we are currently editing).
    pub async fn set_local_awareness(
        &self,
        display_name: Option<String>,
        fingerprint: Option<String>,
        snapshot_id: Option<String>,
    ) {
        let mut state = self.awareness.lock().await;
        if display_name.is_some() {
            state.display_name = display_name;
        }
        state.active_fingerprint = fingerprint;
        state.active_snapshot_id = snapshot_id;
    }
    pub async fn get_peer_awareness(
        &self,
        peer_endpoint_id: &str,
    ) -> Result<shade_io::p2p::AwarenessState, String> {
        self.require_p2p()?
            .get_peer_awareness(peer_endpoint_id)
            .await
            .map_err(|error| error.to_string())
    }
    /// Pull snapshots from a peer for `fingerprint` that we don't have locally.
    pub async fn sync_peer_snapshots(
        &self,
        peer_endpoint_id: &str,
        fingerprint: &str,
    ) -> Result<SyncPeerSnapshotsResult, String> {
        let p2p = self.require_p2p()?;
        Ok(SyncPeerSnapshotsResult {
            synced_ids: self
                .sync_peer_snapshots_for_fingerprint(
                    peer_endpoint_id,
                    fingerprint,
                    &p2p,
                    None,
                )
                .await?,
        })
    }
    /// Bulk-sync a peer's library into the local caches: fetch thumbnails (+their
    /// fingerprints) into the thumbnail cache under `peer://` keys, then pull
    /// all edit snapshots for the learned fingerprints into `edit_versions`.
    ///
    /// Incremental: pictures whose thumbnail is already cached (same `modified_at`)
    /// are skipped, so re-running on opening a peer library is cheap. Progress is
    /// reported as library sync progress.
    pub async fn sync_peer_thumbnails(
        &self,
        peer_endpoint_id: &str,
    ) -> Result<SyncPeerThumbnailsResult, String> {
        let p2p = self.require_p2p()?;
        let pictures = p2p
            .list_peer_pictures(peer_endpoint_id)
            .await
            .map_err(|error| error.to_string())?;
        let cache = &self.thumbnail_cache;
        let library_id = shade_io::peer_library_id(peer_endpoint_id);

        // Incremental: keep only pictures we don't already have a thumbnail for.
        let mut pending: Vec<shade_io::p2p::SharedPicture> = Vec::new();
        for picture in pictures {
            let key = peer_thumbnail_cache_path(
                peer_endpoint_id,
                &picture.id,
                picture.modified_at,
            );
            if cache.get(&key).await?.is_none() {
                pending.push(picture);
            }
        }

        let total = pending.len();
        if total == 0 {
            return Ok(SyncPeerThumbnailsResult {
                thumbnails_synced: 0,
                snapshots_synced: 0,
            });
        }
        self.broadcast_sync_progress(&library_id, total, 0, None);

        let mut completed = 0usize;
        let mut thumbnails_synced = 0usize;
        // fingerprint -> a source picture_id (bare), for snapshot sync. Deduped.
        let mut fingerprints: Vec<(String, String)> = Vec::new();
        let mut seen_fingerprints = std::collections::HashSet::new();

        for chunk in pending.chunks(shade_io::p2p::THUMBNAIL_BATCH_SIZE) {
            let ids: Vec<String> = chunk.iter().map(|p| p.id.clone()).collect();
            let modified_by_id: HashMap<&str, Option<u64>> = chunk
                .iter()
                .map(|p| (p.id.as_str(), p.modified_at))
                .collect();
            let items = p2p
                .get_peer_thumbnail_batch(peer_endpoint_id, &ids)
                .await
                .map_err(|error| error.to_string())?;
            for item in items {
                completed += 1;
                let Some(bytes) = item.bytes else {
                    continue;
                };
                let modified_at = modified_by_id
                    .get(item.picture_id.as_str())
                    .copied()
                    .flatten();
                let key = peer_thumbnail_cache_path(
                    peer_endpoint_id,
                    &item.picture_id,
                    modified_at,
                );
                // Store with no fingerprint to match the on-demand peer caching
                // path (peer:// thumbnails serve from cache without one) and avoid
                // the shared cache-hit path rewriting images.source_name to the
                // prefixed peer path. We still use the fingerprint below.
                cache.put(&key, None, &bytes).await?;
                thumbnails_synced += 1;
                if let Some(fingerprint) = item.fingerprint {
                    self.register_image_source(&fingerprint, Some(&item.picture_id))
                        .await?;
                    if seen_fingerprints.insert(fingerprint.clone()) {
                        fingerprints.push((fingerprint, item.picture_id.clone()));
                    }
                }
            }
            self.broadcast_sync_progress(&library_id, total, completed, None);
        }

        // Bulk snapshot sync for everything we just learned a fingerprint for.
        let mut snapshots_synced = 0usize;
        for (fingerprint, source) in &fingerprints {
            match self
                .sync_peer_snapshots_for_fingerprint(
                    peer_endpoint_id,
                    fingerprint,
                    &p2p,
                    Some(source),
                )
                .await
            {
                Ok(ids) => snapshots_synced += ids.len(),
                Err(error) => {
                    log::warn!("peer snapshot sync failed for {fingerprint}: {error}");
                }
            }
        }

        self.broadcast_sync_progress(&library_id, total, total, None);
        Ok(SyncPeerThumbnailsResult {
            thumbnails_synced,
            snapshots_synced,
        })
    }
    /// Fetch metadata from a peer for the given file hashes and apply it locally
    /// using last-write-wins for ratings and additive union for tags.
    pub async fn apply_peer_metadata(
        &self,
        peer_endpoint_id: &str,
        fingerprints: Vec<String>,
    ) -> Result<ApplyPeerMetadataResult, String> {
        let p2p = self.require_p2p()?;
        let result = self
            .merge_peer_metadata(&p2p, peer_endpoint_id, &fingerprints)
            .await?;
        self.emit(AppEvent::MediaMetadataChanged { fingerprints });
        Ok(result)
    }
    pub async fn merge_peer_metadata(
        &self,
        p2p: &shade_io::p2p::LocalPeerDiscovery,
        peer_endpoint_id: &str,
        fingerprints: &[String],
    ) -> Result<ApplyPeerMetadataResult, String> {
        if fingerprints.is_empty() {
            return Ok(ApplyPeerMetadataResult {
                ratings_updated: 0,
                tags_added: 0,
            });
        }
        let peer_metadata = p2p
            .get_peer_metadata(peer_endpoint_id, fingerprints)
            .await
            .map_err(|e| e.to_string())?;
        if peer_metadata.is_empty() {
            return Ok(ApplyPeerMetadataResult {
                ratings_updated: 0,
                tags_added: 0,
            });
        }
        let conn = self.library_db_conn().await;
        let mut ratings_updated: u32 = 0;
        let mut tags_added: u32 = 0;

        for meta in peer_metadata {
            // ── Rating: last-write-wins ──────────────────────────────────────
            if let Some(peer_rating) = meta.rating {
                let peer_ts = meta.rating_updated_at.unwrap_or(0);
                let local_ts: i64 = conn
                    .query(
                        "SELECT updated_at FROM media_ratings WHERE fingerprint = ?1 LIMIT 1",
                        [meta.fingerprint.as_str()],
                    )
                    .await
                    .map_err(|e| e.to_string())?
                    .next()
                    .await
                    .map_err(|e| e.to_string())?
                    .and_then(|row| row.get::<i64>(0).ok())
                    .unwrap_or(0);

                if peer_ts > local_ts {
                    conn.execute(
                        "INSERT INTO media_ratings (fingerprint, rating, updated_at)
                         VALUES (?1, ?2, ?3)
                         ON CONFLICT(fingerprint)
                         DO UPDATE SET rating = excluded.rating, updated_at = excluded.updated_at",
                        libsql::params![meta.fingerprint.as_str(), i64::from(peer_rating), peer_ts],
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    ratings_updated += 1;
                }
            }

            // ── Tags: additive union ─────────────────────────────────────────
            if !meta.tags.is_empty() {
                let peer_tags_ts = meta.tags_updated_at.unwrap_or(0);
                let mut existing_tags = std::collections::HashSet::new();
                let mut tag_rows = conn
                    .query(
                        "SELECT tag FROM media_tags WHERE fingerprint = ?1",
                        [meta.fingerprint.as_str()],
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                while let Some(row) = tag_rows.next().await.map_err(|e| e.to_string())? {
                    if let Ok(tag) = row.get::<String>(0) {
                        existing_tags.insert(tag);
                    }
                }
                for tag in &meta.tags {
                    if !existing_tags.contains(tag) {
                        conn.execute(
                            "INSERT INTO media_tags (fingerprint, tag, updated_at)
                             VALUES (?1, ?2, ?3)",
                            libsql::params![
                                meta.fingerprint.as_str(),
                                tag.as_str(),
                                peer_tags_ts
                            ],
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                        tags_added += 1;
                    }
                }
            }
        }

        Ok(ApplyPeerMetadataResult {
            ratings_updated,
            tags_added,
        })
    }
    pub async fn open_peer_image(
        &self,
        peer_endpoint_id: &str,
        picture_id: String,
        file_name: Option<String>,
    ) -> Result<LayerInfoResponse, String> {
        let open_request_id = self.editor().begin_open_request();
        let peer = self.require_p2p()?;
        let bytes = peer
            .get_peer_image_bytes(peer_endpoint_id, &picture_id)
            .await
            .map_err(|error| error.to_string())?;
        let fingerprint = shade_io::fingerprint_from_bytes(&bytes).to_hex();
        let _ = self
            .sync_peer_snapshots_for_fingerprint(
                peer_endpoint_id,
                &fingerprint,
                &peer,
                Some(&picture_id),
            )
            .await;
        self.register_image_source(&fingerprint, Some(&picture_id))
            .await?;
        let persisted = self.load_latest_edit_version(&fingerprint).await?;
        let (image, info) = tokio::task::spawn_blocking(move || {
            shade_io::decode_image_bytes_with_info(&bytes, file_name.as_deref())
        })
        .await
        .map_err(|e| e.to_string())??;
        self.install_opened_image(
            open_request_id,
            fingerprint,
            Some(picture_id),
            persisted,
            |st| {
                st.replace_with_linear_image(
                    image.pixels.to_vec(),
                    image.width,
                    image.height,
                    info.bit_depth,
                )
            },
        )
    }
}

/// Serves the local library to peers. Holds the app weakly: the app owns the
/// p2p endpoint that owns this provider.
pub struct AppPeerProvider {
    pub app: Weak<App>,
}
impl AppPeerProvider {
    pub fn app(&self) -> anyhow::Result<Arc<App>> {
        self.app
            .upgrade()
            .ok_or_else(|| anyhow::anyhow!("app has shut down"))
    }
}
#[async_trait::async_trait]
impl shade_io::p2p::PeerProvider for AppPeerProvider {
    async fn authorize_peer(&self, peer_endpoint_id: &str) -> anyhow::Result<()> {
        self.app()?
            .confirm_and_pair_peer(
                peer_endpoint_id,
                PairingRequest::Inbound {
                    peer_endpoint_id: peer_endpoint_id.to_owned(),
                },
            )
            .await
            .map_err(anyhow::Error::msg)
    }

    async fn list_pictures(&self) -> anyhow::Result<Vec<shade_io::p2p::SharedPicture>> {
        self.app()?
            .load_picture_entries()
            .map_err(anyhow::Error::msg)
    }

    async fn get_thumbnail(&self, picture_id: &str) -> anyhow::Result<Vec<u8>> {
        self.app()?
            .load_thumbnail_bytes(picture_id)
            .await
            .map_err(anyhow::Error::msg)
    }

    async fn get_thumbnails(
        &self,
        picture_ids: &[String],
    ) -> anyhow::Result<Vec<shade_io::p2p::PeerThumbnail>> {
        let app = self.app()?;
        let mut items = Vec::with_capacity(picture_ids.len());
        for picture_id in picture_ids {
            // Generate (and locally cache) the thumbnail, then recover the
            // fingerprint the wrapper discards by reading it back from the cache
            // under the same key the load used.
            let bytes = app.load_thumbnail_bytes(picture_id).await.ok();
            let fingerprint = if bytes.is_some() {
                app.thumbnail_cache
                    .get(&shade_io::thumbnail_cache_key(picture_id))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|(fingerprint, _)| fingerprint)
            } else {
                None
            };
            items.push(shade_io::p2p::PeerThumbnail {
                picture_id: picture_id.clone(),
                bytes,
                fingerprint,
            });
        }
        Ok(items)
    }

    async fn get_image_bytes(&self, picture_id: &str) -> anyhow::Result<Vec<u8>> {
        self.app()?
            .load_picture_bytes(picture_id)
            .await
            .map_err(anyhow::Error::msg)
    }

    async fn get_awareness(&self) -> anyhow::Result<shade_io::p2p::AwarenessState> {
        Ok(self.app()?.awareness.lock().await.clone())
    }

    async fn list_snapshots(
        &self,
        fingerprint: &str,
    ) -> anyhow::Result<Vec<shade_io::p2p::SyncSnapshotInfo>> {
        let app = self.app()?;
        let conn = app.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT id, created_at FROM edit_versions WHERE fingerprint = ?1 ORDER BY created_at DESC",
                [fingerprint],
            )
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        let mut list = Vec::new();
        while let Some(row) = rows
            .next()
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?
        {
            let id = row
                .get::<String>(0)
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let created_at = row
                .get::<i64>(1)
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            list.push(shade_io::p2p::SyncSnapshotInfo { id, created_at });
        }
        Ok(list)
    }

    async fn get_snapshot_data(&self, id: &str) -> anyhow::Result<Vec<u8>> {
        let app = self.app()?;
        let conn = app.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT layers_json FROM edit_versions WHERE id = ?1 LIMIT 1",
                [id],
            )
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        let Some(row) = rows
            .next()
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?
        else {
            return Err(anyhow::anyhow!("snapshot not found: {id}"));
        };
        let layers_json = row
            .get::<String>(0)
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        Ok(layers_json.into_bytes())
    }

    async fn get_metadata(
        &self,
        fingerprints: &[String],
    ) -> anyhow::Result<Vec<shade_io::p2p::PictureMetadata>> {
        if fingerprints.is_empty() {
            return Ok(Vec::new());
        }
        let app = self.app()?;
        let conn = app.library_db_conn().await;
        let mut result = Vec::new();
        for fingerprint in fingerprints {
            let mut rating_rows = conn
                .query(
                    "SELECT rating, updated_at FROM media_ratings WHERE fingerprint = ?1 LIMIT 1",
                    [fingerprint.as_str()],
                )
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let (rating, rating_updated_at) = if let Some(row) = rating_rows
                .next()
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?
            {
                let r = row
                    .get::<i64>(0)
                    .ok()
                    .and_then(|value| u8::try_from(value).ok());
                let t = row.get::<i64>(1).ok();
                (r, t)
            } else {
                (None, None)
            };
            let mut tag_rows = conn
                .query(
                    "SELECT tag, updated_at FROM media_tags WHERE fingerprint = ?1",
                    [fingerprint.as_str()],
                )
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let mut tags = Vec::new();
            let mut tags_updated_at: Option<i64> = None;
            while let Some(row) = tag_rows
                .next()
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?
            {
                let tag = row
                    .get::<String>(0)
                    .map_err(|e| anyhow::anyhow!(e.to_string()))?;
                let t = row.get::<i64>(1).ok();
                tags.push(tag);
                if let Some(t) = t {
                    tags_updated_at =
                        Some(tags_updated_at.map_or(t, |existing| existing.max(t)));
                }
            }
            result.push(shade_io::p2p::PictureMetadata {
                fingerprint: fingerprint.clone(),
                rating,
                tags,
                rating_updated_at,
                tags_updated_at,
            });
        }
        Ok(result)
    }
}
