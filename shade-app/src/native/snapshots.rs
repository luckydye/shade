use crate::editor::{ensure_masks_restored, EditData, PersistedEditVersion};
use crate::native::app::App;
use crate::native::events::AppEvent;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Debug)]
pub struct EditSnapshotInfo {
    pub id: String,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct SnapshotInfo {
    pub id: String,
    pub display_index: i64,
    pub created_at: i64,
    pub is_current: bool,
    pub peer_origin: Option<String>,
}
impl SnapshotInfo {
    /// `created_at` as local date and time, for snapshot lists.
    pub fn created_at_label(&self) -> String {
        use chrono::TimeZone;
        chrono::Local
            .timestamp_millis_opt(self.created_at)
            .single()
            .expect("snapshot timestamps are written by this app and always valid")
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct LoadSnapshotParams {
    pub id: String,
}

impl App {
    pub async fn snapshot_ids_by_source_name(
        &self,
    ) -> crate::Result<HashMap<String, String>> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT i.source_name, ev.id
             FROM images i
             JOIN edit_versions ev ON ev.fingerprint = i.fingerprint
             WHERE i.source_name IS NOT NULL
             AND ev.created_at = (
                 SELECT MAX(ev2.created_at)
                 FROM edit_versions ev2
                 WHERE ev2.fingerprint = i.fingerprint
             )",
                (),
            )
            .await
            .map_err(crate::Error::from)?;
        let mut snapshot_ids: HashMap<String, String> = HashMap::new();
        while let Some(row) = rows.next().await.map_err(crate::Error::from)? {
            let source_name = row.get::<String>(0).map_err(crate::Error::from)?;
            let id = row.get::<String>(1).map_err(crate::Error::from)?;
            snapshot_ids.insert(source_name, id);
        }
        Ok(snapshot_ids)
    }
    pub async fn fingerprints_by_source_name(&self) -> crate::Result<HashMap<String, String>> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query("SELECT source_name, fingerprint FROM images WHERE source_name IS NOT NULL", ())
            .await
            .map_err(crate::Error::from)?;
        let mut fingerprints = HashMap::new();
        while let Some(row) = rows.next().await.map_err(crate::Error::from)? {
            fingerprints.insert(
                row.get::<String>(0).map_err(crate::Error::from)?,
                row.get::<String>(1).map_err(crate::Error::from)?,
            );
        }
        Ok(fingerprints)
    }
    pub async fn load_latest_edit_version(
        &self,
        fingerprint: &str,
    ) -> crate::Result<Option<PersistedEditVersion>> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT id, layers_json
             FROM edit_versions
             WHERE fingerprint = ?1
             ORDER BY created_at DESC
             LIMIT 1",
                [fingerprint],
            )
            .await
            .map_err(crate::Error::from)?;
        let Some(row) = rows.next().await.map_err(crate::Error::from)? else {
            return Ok(None);
        };
        let id = row.get::<String>(0).map_err(crate::Error::from)?;
        let layers_json = row.get::<String>(1).map_err(crate::Error::from)?;
        drop(rows);
        drop(conn);
        Ok(Some(self.load_stored_version(id, &layers_json).await?))
    }
    pub async fn load_latest_edit_version_by_source(
        &self,
        source_name: &str,
    ) -> crate::Result<Option<PersistedEditVersion>> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT ev.id, ev.layers_json
             FROM images i
             JOIN edit_versions ev ON ev.fingerprint = i.fingerprint
             WHERE i.source_name = ?1
             ORDER BY ev.created_at DESC
             LIMIT 1",
                [source_name],
            )
            .await
            .map_err(crate::Error::from)?;
        let Some(row) = rows.next().await.map_err(crate::Error::from)? else {
            return Ok(None);
        };
        let id = row.get::<String>(0).map_err(crate::Error::from)?;
        let layers_json = row.get::<String>(1).map_err(crate::Error::from)?;
        drop(rows);
        drop(conn);
        Ok(Some(self.load_stored_version(id, &layers_json).await?))
    }
    /// Latest edit version by fingerprint, else by `source_name`.
    pub async fn load_latest_edit_version_for(
        &self,
        fingerprint: &str,
        source_name: Option<&str>,
    ) -> crate::Result<Option<PersistedEditVersion>> {
        if let Some(persisted) = self.load_latest_edit_version(fingerprint).await? {
            return Ok(Some(persisted));
        }
        match source_name {
            Some(source_name) => {
                self.load_latest_edit_version_by_source(source_name).await
            }
            None => Ok(None),
        }
    }
    pub async fn latest_snapshot_created_at(&self, source_name: &str) -> Option<i64> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT ev.created_at
             FROM images i
             JOIN edit_versions ev ON ev.fingerprint = i.fingerprint
             WHERE i.source_name = ?1
             ORDER BY ev.created_at DESC
             LIMIT 1",
                [source_name],
            )
            .await
            .ok()?;
        rows.next().await.ok()??.get::<i64>(0).ok()
    }
    pub async fn has_snapshot_for_source(
        &self,
        source_name: &str,
    ) -> crate::Result<bool> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT 1
             FROM images i
             JOIN edit_versions ev ON ev.fingerprint = i.fingerprint
             WHERE i.source_name = ?1
             LIMIT 1",
                [source_name],
            )
            .await
            .map_err(crate::Error::from)?;
        Ok(rows.next().await.map_err(crate::Error::from)?.is_some())
    }
    pub async fn register_image_source(
        &self,
        fingerprint: &str,
        source_name: Option<&str>,
    ) -> crate::Result<()> {
        let conn = self.library_db_conn().await;
        let now = shade_io::media_metadata::unix_timestamp_millis()?;
        conn.execute(
            "INSERT INTO images (fingerprint, source_name, created_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(fingerprint) DO UPDATE SET source_name = excluded.source_name",
            libsql::params![fingerprint, source_name, now],
        )
        .await
        .map_err(crate::Error::from)?;
        Ok(())
    }
    /// Persists a snapshot and returns its UUID id.
    /// If `id` is given (e.g. when inserting a synced peer snapshot), that id is used;
    /// otherwise a new UUID v4 is generated.
    pub async fn persist_snapshot(
        &self,
        fingerprint: &str,
        source_name: Option<&str>,
        id: Option<&str>,
        peer_origin: Option<&str>,
        data: EditData,
    ) -> crate::Result<String> {
        let layers_json = self.store_layer_data(data).await?;
        self.register_image_source(fingerprint, source_name).await?;
        let conn = self.library_db_conn().await;
        let now = shade_io::media_metadata::unix_timestamp_millis()?;
        let snapshot_id = id
            .map(|s| s.to_owned())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        conn.execute(
        "INSERT OR IGNORE INTO edit_versions (id, fingerprint, created_at, layers_json, peer_origin)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        libsql::params![
            snapshot_id.as_str(),
            fingerprint,
            now,
            layers_json,
            peer_origin,
        ],
    )
    .await
    .map_err(crate::Error::from)?;
        Ok(snapshot_id)
    }
    /// Persists the current edit state. If there is already a current snapshot
    /// id, it updates that snapshot in place. Otherwise creates a new snapshot.
    pub async fn persist_current_edit_version(&self) -> crate::Result<String> {
        let (fingerprint, source_name, data, current_snapshot_id) = {
            let st = self.editor();
            let fingerprint = st.current_image_hash.clone().ok_or_else(|| {
                "cannot persist edits without a loaded image hash".to_string()
            })?;
            (
                fingerprint,
                st.current_image_source.clone(),
                st.doc.edit_data(),
                st.current_snapshot_id.clone(),
            )
        };
        let id = if let Some(existing_id) = current_snapshot_id {
            let layers_json = self.store_layer_data(data).await?;
            let conn = self.library_db_conn().await;
            let now = shade_io::media_metadata::unix_timestamp_millis()?;
            // Upsert: a peer may have deleted this version while it was open;
            // the newer local edit wins and resurrects it.
            conn.execute(
                "INSERT INTO edit_versions (id, fingerprint, created_at, layers_json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                     layers_json = excluded.layers_json,
                     created_at = excluded.created_at",
                libsql::params![
                    existing_id.as_str(),
                    fingerprint.as_str(),
                    now,
                    layers_json,
                ],
            )
            .await
            .map_err(crate::Error::from)?;
            conn.execute(
                "DELETE FROM edit_version_tombstones WHERE id = ?1",
                [existing_id.as_str()],
            )
            .await
            .map_err(crate::Error::from)?;
            existing_id
        } else {
            self.persist_snapshot(&fingerprint, source_name.as_deref(), None, None, data)
                .await?
        };
        self.editor().current_snapshot_id = Some(id.clone());
        Ok(id)
    }
    pub async fn save_new_snapshot(&self) -> crate::Result<String> {
        let (fingerprint, source_name, data) = {
            let st = self.editor();
            let fingerprint = st.current_image_hash.clone().ok_or_else(|| {
                "cannot save a snapshot without a loaded image hash".to_string()
            })?;
            (
                fingerprint,
                st.current_image_source.clone(),
                st.doc.edit_data(),
            )
        };
        let id = self
            .persist_snapshot(&fingerprint, source_name.as_deref(), None, None, data)
            .await?;
        self.editor().current_snapshot_id = Some(id.clone());
        Ok(id)
    }
    pub async fn list_snapshots_for_file(
        &self,
        fingerprint: &str,
        current_snapshot_id: Option<&str>,
    ) -> crate::Result<Vec<SnapshotInfo>> {
        let conn = self.library_db_conn().await;
        // ROW_NUMBER ordered by created_at gives a stable display index.
        let mut rows = conn
            .query(
                "SELECT id, created_at, peer_origin,
                    ROW_NUMBER() OVER (ORDER BY created_at) AS display_index
             FROM edit_versions
             WHERE fingerprint = ?1
             ORDER BY created_at DESC",
                [fingerprint],
            )
            .await
            .map_err(crate::Error::from)?;
        let mut snapshots = Vec::new();
        while let Some(row) = rows.next().await.map_err(crate::Error::from)? {
            let id = row.get::<String>(0).map_err(crate::Error::from)?;
            let created_at = row.get::<i64>(1).map_err(crate::Error::from)?;
            let peer_origin = row.get::<Option<String>>(2).map_err(crate::Error::from)?;
            let display_index = row.get::<i64>(3).map_err(crate::Error::from)?;
            snapshots.push(SnapshotInfo {
                is_current: current_snapshot_id == Some(id.as_str()),
                id,
                display_index,
                created_at,
                peer_origin,
            });
        }
        Ok(snapshots)
    }
    pub async fn load_snapshot_by_id(
        &self,
        fingerprint: &str,
        id: &str,
    ) -> crate::Result<PersistedEditVersion> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT layers_json
             FROM edit_versions
             WHERE fingerprint = ?1 AND id = ?2
             LIMIT 1",
                libsql::params![fingerprint, id],
            )
            .await
            .map_err(crate::Error::from)?;
        let Some(row) = rows.next().await.map_err(crate::Error::from)? else {
            return Err(format!("unknown snapshot id: {id}").into());
        };
        let layers_json = row.get::<String>(0).map_err(crate::Error::from)?;
        drop(rows);
        drop(conn);
        self.load_stored_version(id.to_owned(), &layers_json).await
    }
    /// Save the current edits as a new snapshot and notify the host.
    pub async fn save_snapshot(&self) -> crate::Result<EditSnapshotInfo> {
        let id = self.save_new_snapshot().await?;
        let fingerprint = self.editor().current_image_hash.clone();
        self.emit(AppEvent::SnapshotSaved {
            fingerprint,
            id: id.clone(),
        });
        Ok(EditSnapshotInfo { id })
    }
    pub async fn list_snapshots(&self) -> crate::Result<Vec<SnapshotInfo>> {
        let (fingerprint, current_snapshot_id) = {
            let st = self.editor();
            (
                st.current_image_hash.clone(),
                st.current_snapshot_id.clone(),
            )
        };
        let Some(fingerprint) = fingerprint else {
            return Ok(Vec::new());
        };
        self.list_snapshots_for_file(&fingerprint, current_snapshot_id.as_deref())
            .await
    }
    pub async fn load_snapshot(&self, params: LoadSnapshotParams) -> crate::Result<()> {
        let fingerprint =
            self.editor().current_image_hash.clone().ok_or_else(|| {
                "cannot load a snapshot without a loaded image".to_string()
            })?;
        let snapshot = self.load_snapshot_by_id(&fingerprint, &params.id).await?;
        let mask_errors = {
            let mut st = self.editor();
            let id = snapshot.id.clone();
            let mask_errors = st.replace_with_version(snapshot)?;
            st.current_snapshot_id = Some(id);
            mask_errors
        };
        self.broadcast_layer_stack();
        ensure_masks_restored(mask_errors)
    }
}
