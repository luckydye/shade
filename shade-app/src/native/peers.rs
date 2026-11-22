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
    pub fingerprint: Option<String>,
    pub has_snapshots: bool,
    pub latest_snapshot_id: Option<String>,
}
#[derive(Serialize, Debug)]
pub struct SyncPeerThumbnailsResult {
    pub thumbnails_synced: usize,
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
    pub async fn is_peer_online(&self, peer_endpoint_id: &str) -> bool {
        self.discovered_peers_by_endpoint()
            .await
            .contains_key(peer_endpoint_id)
    }
    pub async fn require_peer_online(&self, peer_endpoint_id: &str) -> Result<(), String> {
        if self.is_peer_online(peer_endpoint_id).await {
            return Ok(());
        }
        Err(format!("device {peer_endpoint_id} is offline"))
    }
    /// The peer's pictures: fetched live and remembered while it is online, the
    /// last remembered listing while it is offline.
    pub async fn list_peer_pictures(
        &self,
        peer_endpoint_id: &str,
    ) -> Result<Vec<PeerPictureInfo>, String> {
        let library_id = shade_io::peer_library_id(peer_endpoint_id);
        let pictures = if self.is_peer_online(peer_endpoint_id).await {
            let mut pictures: Vec<shade_io::IndexedLibraryImage> = self
                .require_p2p()?
                .list_peer_pictures(peer_endpoint_id)
                .await
                .map_err(|error| error.to_string())?
                .into_iter()
                .map(|picture| shade_io::IndexedLibraryImage {
                    path: picture.id,
                    name: picture.name,
                    modified_at: picture.modified_at,
                    rating: None,
                })
                .collect();
            shade_io::sort_indexed_library_items(&mut pictures);
            shade_io::replace_persisted_library_index_by_root(
                &self.library_index_db,
                &library_id,
                peer_endpoint_id,
                &pictures,
            )
            .await?;
            pictures
        } else {
            shade_io::load_persisted_library_index_by_root(
                &self.library_index_db,
                &library_id,
                peer_endpoint_id,
            )
            .await?
            .map_or_else(Vec::new, |index| index.items)
        };
        let snapshot_ids = self.snapshot_ids_by_source_name().await?;
        let fingerprints = self.fingerprints_by_source_name().await?;
        Ok(pictures
            .into_iter()
            .map(|picture| {
                let latest_snapshot_id = snapshot_ids.get(&picture.path).cloned();
                PeerPictureInfo {
                    fingerprint: fingerprints.get(&picture.path).cloned(),
                    id: picture.path,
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
    /// Bulk-sync a peer's library into the local caches: fetch thumbnails into
    /// the thumbnail cache under `peer://` keys and register their fingerprints
    /// as image sources, so edits pulled by the peer edit sync show up on them.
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
            });
        }
        self.broadcast_sync_progress(&library_id, total, 0, None);

        let mut completed = 0usize;
        let mut thumbnails_synced = 0usize;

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
                // prefixed peer path.
                cache.put(&key, None, &bytes).await?;
                thumbnails_synced += 1;
                if let Some(fingerprint) = item.fingerprint {
                    self.register_image_source(&fingerprint, Some(&item.picture_id))
                        .await?;
                }
            }
            self.broadcast_sync_progress(&library_id, total, completed, None);
        }

        self.broadcast_sync_progress(&library_id, total, total, None);
        Ok(SyncPeerThumbnailsResult { thumbnails_synced })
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
        let app = self.app()?;
        app.emit(AppEvent::PeerImageServed);
        app.load_picture_bytes(picture_id)
            .await
            .map_err(anyhow::Error::msg)
    }

    async fn get_awareness(&self) -> anyhow::Result<shade_io::p2p::AwarenessState> {
        Ok(self.app()?.awareness.lock().await.clone())
    }

    async fn list_edit_changes(
        &self,
        after_seq: i64,
        limit: usize,
    ) -> anyhow::Result<Vec<shade_io::p2p::EditChange>> {
        self.app()?
            .list_edit_changes(after_seq, limit)
            .await
            .map_err(anyhow::Error::msg)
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

    async fn get_edit_asset(
        &self,
        hash: &str,
    ) -> anyhow::Result<shade_io::p2p::PeerEditAsset> {
        let asset = self
            .app()?
            .get_edit_asset(hash)
            .await
            .map_err(anyhow::Error::msg)?;
        Ok(shade_io::p2p::PeerEditAsset {
            bytes: asset.bytes,
            name: asset.name,
        })
    }

    async fn list_metadata_changes(
        &self,
        after_seq: i64,
        limit: usize,
    ) -> anyhow::Result<Vec<shade_io::p2p::MetadataChange>> {
        self.app()?
            .list_metadata_changes(after_seq, limit)
            .await
            .map_err(anyhow::Error::msg)
    }
}
