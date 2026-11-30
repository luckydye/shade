//! Lazy, bidirectional sync of edits, ratings and tags between paired peers.
//!
//! Every device periodically pulls the changes each online paired peer made
//! since the last pull. Conflicts resolve by latest edit wins:
//! - edits: per snapshot id, the higher `created_at` (edit) or `deleted_at`
//!   (deletion) is kept; on a tie the deletion wins.
//! - ratings and tags: per fingerprint, the rating and the tag set (as a
//!   whole) each keep the side with the higher `*_updated_at`, which also
//!   covers removals.

use crate::editor::parse_layer_data;
use crate::native::app::App;
use crate::native::events::AppEvent;
use crate::native::snapshots::LoadSnapshotParams;
use shade_io::p2p::{EditChange, LocalPeerDiscovery, MetadataChange};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

pub const PEER_SYNC_INTERVAL: Duration = Duration::from_secs(30);

/// How far this device has pulled a peer's change feeds, in the peer's
/// `changed_seq` clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct PeerSyncCursors {
    pub edits: i64,
    pub metadata: i64,
}

/// Delete edit version `id` unless it was edited after `deleted_at`, and record
/// the deletion as a tombstone so peers learn about it. Returns whether a row
/// was removed.
pub async fn delete_edit_version(
    conn: &libsql::Connection,
    id: &str,
    fingerprint: &str,
    deleted_at: i64,
) -> crate::Result<bool> {
    let removed = conn
        .execute(
            "DELETE FROM edit_versions WHERE id = ?1 AND created_at <= ?2",
            libsql::params![id, deleted_at],
        )
        .await
        .map_err(crate::Error::from)?;
    conn.execute(
        "INSERT INTO edit_version_tombstones (id, fingerprint, deleted_at)
         SELECT ?1, ?2, ?3
         WHERE NOT EXISTS (SELECT 1 FROM edit_versions WHERE id = ?1)
         ON CONFLICT(id) DO UPDATE SET deleted_at = excluded.deleted_at
         WHERE excluded.deleted_at > edit_version_tombstones.deleted_at",
        libsql::params![id, fingerprint, deleted_at],
    )
    .await
    .map_err(crate::Error::from)?;
    Ok(removed > 0)
}

impl App {
    /// Pull edits, ratings and tags from all online paired peers every
    /// [`PEER_SYNC_INTERVAL`] or when woken by [`App::wake_peer_sync`]. Runs for
    /// the app's lifetime; per-peer cursors live only in this task.
    pub fn spawn_peer_sync(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let wake = self.peer_sync_wake.clone();
        tokio::spawn(async move {
            let mut cursors: HashMap<String, PeerSyncCursors> = HashMap::new();
            while let Some(app) = weak.upgrade() {
                app.sync_paired_peers(&mut cursors).await;
                drop(app);
                tokio::select! {
                    _ = tokio::time::sleep(PEER_SYNC_INTERVAL) => {}
                    _ = wake.notified() => {}
                }
            }
        });
    }
    pub fn wake_peer_sync(&self) {
        self.peer_sync_wake.notify_one();
    }
    pub async fn sync_paired_peers(&self, cursors: &mut HashMap<String, PeerSyncCursors>) {
        let config = match self.load_app_config() {
            Ok(config) => config,
            Err(error) => {
                log::error!("failed to load config for peer sync: {error}");
                return;
            }
        };
        let online = self.discovered_peers_by_endpoint().await;
        let paired_online = config.libraries.iter().filter_map(|library| match library {
            shade_io::LibraryConfig::Peer(peer) if online.contains_key(&peer.peer_id) => {
                Some(peer.peer_id.clone())
            }
            _ => None,
        });
        for peer_id in paired_online {
            let cursor = cursors.entry(peer_id.clone()).or_default();
            match self.sync_peer_edits(&peer_id, cursor.edits).await {
                Ok(seq) => cursor.edits = seq,
                Err(error) => log::error!("failed to sync edits from peer {peer_id}: {error}"),
            }
            match self.sync_peer_metadata(&peer_id, cursor.metadata).await {
                Ok(seq) => cursor.metadata = seq,
                Err(error) => {
                    log::error!("failed to sync ratings and tags from peer {peer_id}: {error}")
                }
            }
        }
    }
    /// Apply the peer's edit changes after `after_seq`. Returns the new cursor.
    pub async fn sync_peer_edits(
        &self,
        peer_endpoint_id: &str,
        after_seq: i64,
    ) -> crate::Result<i64> {
        let p2p = self.require_p2p()?;
        let changes = p2p
            .list_peer_edit_changes(peer_endpoint_id, after_seq)
            .await
            .map_err(crate::Error::from)?;
        let mut cursor = after_seq;
        let mut changed_fingerprints = BTreeSet::new();
        for change in changes {
            let applied = if change.deleted {
                let conn = self.library_db_conn().await;
                delete_edit_version(&conn, &change.id, &change.fingerprint, change.updated_at)
                    .await?
            } else {
                self.apply_peer_edit(&p2p, peer_endpoint_id, &change).await?
            };
            if applied {
                changed_fingerprints.insert(change.fingerprint);
            }
            cursor = change.changed_seq;
        }
        if !changed_fingerprints.is_empty() {
            self.show_latest_edit_if_open(&changed_fingerprints).await?;
            self.emit(AppEvent::PeerEditsSynced {
                fingerprints: changed_fingerprints.into_iter().collect(),
            });
        }
        Ok(cursor)
    }
    /// Load the latest edit version into the editor when the open image is
    /// among `fingerprints`, so the editor never keeps (and later overwrites)
    /// a version a peer replaced.
    pub async fn show_latest_edit_if_open(
        &self,
        fingerprints: &BTreeSet<String>,
    ) -> crate::Result<()> {
        let open = self.editor().current_image_hash.clone();
        let Some(open) = open.filter(|open| fingerprints.contains(open)) else {
            return Ok(());
        };
        // A pulled deletion may have removed the last version; keep the editor as is.
        let Some(latest) = self.load_latest_edit_version(&open).await? else {
            return Ok(());
        };
        self.load_snapshot(LoadSnapshotParams { id: latest.id }).await
    }
    /// Store the peer's version of `change` if it is newer than the local row
    /// and any local deletion of it. Returns whether it was stored.
    pub async fn apply_peer_edit(
        &self,
        p2p: &LocalPeerDiscovery,
        peer_endpoint_id: &str,
        change: &EditChange,
    ) -> crate::Result<bool> {
        {
            let conn = self.library_db_conn().await;
            let mut rows = conn
                .query(
                    "SELECT 1 FROM edit_versions WHERE id = ?1 AND created_at >= ?2
                     UNION ALL
                     SELECT 1 FROM edit_version_tombstones WHERE id = ?1 AND deleted_at >= ?2",
                    libsql::params![change.id.as_str(), change.updated_at],
                )
                .await
                .map_err(crate::Error::from)?;
            if rows.next().await.map_err(crate::Error::from)?.is_some() {
                return Ok(false);
            }
        }
        let bytes = p2p
            .get_peer_snapshot_data(peer_endpoint_id, &change.id)
            .await
            .map_err(crate::Error::from)?;
        let layers_json = String::from_utf8(bytes).map_err(|e| crate::Error::Invalid(e.to_string()))?;
        let data = parse_layer_data(&layers_json)?;
        data.ensure_no_base_image().map_err(crate::Error::from)?;
        // The row refers to its binary data by hash: pull what is missing
        // first, so a stored version always loads complete.
        self.fetch_missing_peer_assets(p2p, peer_endpoint_id, &data)
            .await?;
        let conn = self.library_db_conn().await;
        let now = shade_io::media_metadata::unix_timestamp_millis()?;
        conn.execute(
            "INSERT OR IGNORE INTO images (fingerprint, source_name, created_at)
             VALUES (?1, NULL, ?2)",
            libsql::params![change.fingerprint.as_str(), now],
        )
        .await
        .map_err(crate::Error::from)?;
        // Re-checks recency under the connection lock: a local edit or deletion
        // may have landed while the data was in flight.
        let stored = conn
            .execute(
                "INSERT INTO edit_versions (id, fingerprint, created_at, layers_json, peer_origin)
                 SELECT ?1, ?2, ?3, ?4, ?5
                 WHERE NOT EXISTS (
                     SELECT 1 FROM edit_version_tombstones WHERE id = ?1 AND deleted_at >= ?3
                 )
                 ON CONFLICT(id) DO UPDATE SET
                     layers_json = excluded.layers_json,
                     created_at = excluded.created_at,
                     peer_origin = excluded.peer_origin
                 WHERE excluded.created_at > edit_versions.created_at",
                libsql::params![
                    change.id.as_str(),
                    change.fingerprint.as_str(),
                    change.updated_at,
                    layers_json,
                    peer_endpoint_id,
                ],
            )
            .await
            .map_err(crate::Error::from)?;
        conn.execute(
            "DELETE FROM edit_version_tombstones WHERE id = ?1 AND deleted_at < ?2",
            libsql::params![change.id.as_str(), change.updated_at],
        )
        .await
        .map_err(crate::Error::from)?;
        Ok(stored > 0)
    }
    /// Local edit changes after `after_seq`, served to peers.
    pub async fn list_edit_changes(
        &self,
        after_seq: i64,
        limit: usize,
    ) -> crate::Result<Vec<EditChange>> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT id, fingerprint, changed_seq, created_at, 0 FROM edit_versions
                 WHERE changed_seq > ?1
                 UNION ALL
                 SELECT id, fingerprint, changed_seq, deleted_at, 1 FROM edit_version_tombstones
                 WHERE changed_seq > ?1
                 ORDER BY changed_seq
                 LIMIT ?2",
                libsql::params![after_seq, limit as i64],
            )
            .await
            .map_err(crate::Error::from)?;
        let mut changes = Vec::new();
        while let Some(row) = rows.next().await.map_err(crate::Error::from)? {
            changes.push(EditChange {
                id: row.get(0).map_err(crate::Error::from)?,
                fingerprint: row.get(1).map_err(crate::Error::from)?,
                changed_seq: row.get(2).map_err(crate::Error::from)?,
                updated_at: row.get(3).map_err(crate::Error::from)?,
                deleted: row.get::<i64>(4).map_err(crate::Error::from)? == 1,
            });
        }
        Ok(changes)
    }
    /// Apply the peer's rating/tag changes after `after_seq`. Returns the new
    /// cursor.
    pub async fn sync_peer_metadata(
        &self,
        peer_endpoint_id: &str,
        after_seq: i64,
    ) -> crate::Result<i64> {
        let changes = self
            .require_p2p()?
            .list_peer_metadata_changes(peer_endpoint_id, after_seq)
            .await
            .map_err(crate::Error::from)?;
        let mut cursor = after_seq;
        let mut changed_fingerprints = Vec::new();
        for change in changes {
            cursor = change.changed_seq;
            if self.apply_peer_metadata(&change).await? {
                changed_fingerprints.push(change.fingerprint);
            }
        }
        if !changed_fingerprints.is_empty() {
            self.emit(AppEvent::MediaMetadataChanged {
                fingerprints: changed_fingerprints,
            });
        }
        Ok(cursor)
    }
    /// Take the peer's rating and/or tag set where they are newer than the
    /// local ones. Returns whether anything changed.
    pub async fn apply_peer_metadata(&self, change: &MetadataChange) -> crate::Result<bool> {
        let conn = self.library_db_conn().await;
        let tx = conn.transaction().await.map_err(crate::Error::from)?;
        let mut rows = tx
            .query(
                "SELECT rating_updated_at, tags_updated_at FROM media_metadata_sync
                 WHERE fingerprint = ?1",
                [change.fingerprint.as_str()],
            )
            .await
            .map_err(crate::Error::from)?;
        let (local_rating_at, local_tags_at) = match rows.next().await.map_err(crate::Error::from)? {
            Some(row) => (
                row.get::<Option<i64>>(0).map_err(crate::Error::from)?,
                row.get::<Option<i64>>(1).map_err(crate::Error::from)?,
            ),
            None => (None, None),
        };
        drop(rows);
        let take_rating = change.rating_updated_at > local_rating_at;
        let take_tags = change.tags_updated_at > local_tags_at;
        if take_rating {
            let updated_at = change.rating_updated_at.expect("newer than local implies set");
            match change.rating {
                Some(rating) => tx
                    .execute(
                        "INSERT INTO media_ratings (fingerprint, rating, updated_at)
                         VALUES (?1, ?2, ?3)
                         ON CONFLICT(fingerprint)
                         DO UPDATE SET rating = excluded.rating, updated_at = excluded.updated_at",
                        libsql::params![change.fingerprint.as_str(), i64::from(rating), updated_at],
                    )
                    .await,
                None => tx
                    .execute(
                        "DELETE FROM media_ratings WHERE fingerprint = ?1",
                        [change.fingerprint.as_str()],
                    )
                    .await,
            }
            .map_err(crate::Error::from)?;
            // Triggers stamp removals with the local time; keep the peer's.
            tx.execute(
                "INSERT INTO media_metadata_sync (fingerprint, rating_updated_at)
                 VALUES (?1, ?2)
                 ON CONFLICT(fingerprint) DO UPDATE SET rating_updated_at = excluded.rating_updated_at",
                libsql::params![change.fingerprint.as_str(), updated_at],
            )
            .await
            .map_err(crate::Error::from)?;
        }
        if take_tags {
            let updated_at = change.tags_updated_at.expect("newer than local implies set");
            tx.execute(
                "DELETE FROM media_tags WHERE fingerprint = ?1",
                [change.fingerprint.as_str()],
            )
            .await
            .map_err(crate::Error::from)?;
            for tag in &change.tags {
                tx.execute(
                    "INSERT INTO media_tags (fingerprint, tag, updated_at) VALUES (?1, ?2, ?3)",
                    libsql::params![change.fingerprint.as_str(), tag.as_str(), updated_at],
                )
                .await
                .map_err(crate::Error::from)?;
            }
            tx.execute(
                "INSERT INTO media_metadata_sync (fingerprint, tags_updated_at)
                 VALUES (?1, ?2)
                 ON CONFLICT(fingerprint) DO UPDATE SET tags_updated_at = excluded.tags_updated_at",
                libsql::params![change.fingerprint.as_str(), updated_at],
            )
            .await
            .map_err(crate::Error::from)?;
        }
        tx.commit().await.map_err(crate::Error::from)?;
        Ok(take_rating || take_tags)
    }
    /// Local rating/tag changes after `after_seq`, served to peers.
    pub async fn list_metadata_changes(
        &self,
        after_seq: i64,
        limit: usize,
    ) -> crate::Result<Vec<MetadataChange>> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT s.fingerprint, s.changed_seq, r.rating, s.rating_updated_at,
                     (SELECT json_group_array(t.tag) FROM media_tags t
                      WHERE t.fingerprint = s.fingerprint),
                     s.tags_updated_at
                 FROM media_metadata_sync s
                 LEFT JOIN media_ratings r ON r.fingerprint = s.fingerprint
                 WHERE s.changed_seq > ?1
                 ORDER BY s.changed_seq
                 LIMIT ?2",
                libsql::params![after_seq, limit as i64],
            )
            .await
            .map_err(crate::Error::from)?;
        let mut changes = Vec::new();
        while let Some(row) = rows.next().await.map_err(crate::Error::from)? {
            let rating = row
                .get::<Option<i64>>(2)
                .map_err(crate::Error::from)?
                .map(|rating| u8::try_from(rating).map_err(|e| crate::Error::Invalid(e.to_string())))
                .transpose()?;
            let tags_json = row.get::<String>(4).map_err(crate::Error::from)?;
            changes.push(MetadataChange {
                fingerprint: row.get(0).map_err(crate::Error::from)?,
                changed_seq: row.get(1).map_err(crate::Error::from)?,
                rating,
                rating_updated_at: row.get(3).map_err(crate::Error::from)?,
                tags: serde_json::from_str(&tags_json).map_err(crate::Error::from)?,
                tags_updated_at: row.get(5).map_err(crate::Error::from)?,
            });
        }
        Ok(changes)
    }
}
