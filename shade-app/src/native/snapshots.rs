use crate::editor::{
    ensure_masks_restored, ensure_non_image_layers, non_image_layer_data, parse_layer_data,
    PersistedEditVersion, PersistedLayerData,
};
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
    ) -> Result<HashMap<String, String>, String> {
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
            .map_err(|e| e.to_string())?;
        let mut snapshot_ids: HashMap<String, String> = HashMap::new();
        while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
            let source_name = row.get::<String>(0).map_err(|e| e.to_string())?;
            let id = row.get::<String>(1).map_err(|e| e.to_string())?;
            snapshot_ids.insert(source_name, id);
        }
        Ok(snapshot_ids)
    }
    pub async fn fingerprints_by_source_name(&self) -> Result<HashMap<String, String>, String> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query("SELECT source_name, fingerprint FROM images WHERE source_name IS NOT NULL", ())
            .await
            .map_err(|e| e.to_string())?;
        let mut fingerprints = HashMap::new();
        while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
            fingerprints.insert(
                row.get::<String>(0).map_err(|e| e.to_string())?,
                row.get::<String>(1).map_err(|e| e.to_string())?,
            );
        }
        Ok(fingerprints)
    }
    pub async fn load_latest_edit_version(
        &self,
        fingerprint: &str,
    ) -> Result<Option<PersistedEditVersion>, String> {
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
            .map_err(|e| e.to_string())?;
        let Some(row) = rows.next().await.map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let id = row.get::<String>(0).map_err(|e| e.to_string())?;
        let layers_json = row.get::<String>(1).map_err(|e| e.to_string())?;
        let data = parse_layer_data(&layers_json)?;
        ensure_non_image_layers(&data.layers)?;
        Ok(Some(PersistedEditVersion { id, data }))
    }
    pub async fn load_latest_edit_version_by_source(
        &self,
        source_name: &str,
    ) -> Result<Option<PersistedEditVersion>, String> {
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
            .map_err(|e| e.to_string())?;
        let Some(row) = rows.next().await.map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let id = row.get::<String>(0).map_err(|e| e.to_string())?;
        let layers_json = row.get::<String>(1).map_err(|e| e.to_string())?;
        let data = parse_layer_data(&layers_json)?;
        ensure_non_image_layers(&data.layers)?;
        Ok(Some(PersistedEditVersion { id, data }))
    }
    /// Latest edit version by fingerprint, else by `source_name`.
    pub async fn load_latest_edit_version_for(
        &self,
        fingerprint: &str,
        source_name: Option<&str>,
    ) -> Result<Option<PersistedEditVersion>, String> {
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
    ) -> Result<bool, String> {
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
            .map_err(|e| e.to_string())?;
        Ok(rows.next().await.map_err(|e| e.to_string())?.is_some())
    }
    pub async fn register_image_source(
        &self,
        fingerprint: &str,
        source_name: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.library_db_conn().await;
        let now = shade_io::media_metadata::unix_timestamp_millis()?;
        conn.execute(
            "INSERT INTO images (fingerprint, source_name, created_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(fingerprint) DO UPDATE SET source_name = excluded.source_name",
            libsql::params![fingerprint, source_name, now],
        )
        .await
        .map_err(|e| e.to_string())?;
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
        data: &PersistedLayerData,
    ) -> Result<String, String> {
        ensure_non_image_layers(&data.layers)?;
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
            serde_json::to_string(data).map_err(|e| e.to_string())?,
            peer_origin,
        ],
    )
    .await
    .map_err(|e| e.to_string())?;
        Ok(snapshot_id)
    }
    /// Persists the current edit state. If there is already a current snapshot
    /// id, it updates that snapshot in place. Otherwise creates a new snapshot.
    pub async fn persist_current_edit_version(&self) -> Result<String, String> {
        let (fingerprint, source_name, data, current_snapshot_id) = {
            let st = self.editor();
            let fingerprint = st.current_image_hash.clone().ok_or_else(|| {
                "cannot persist edits without a loaded image hash".to_string()
            })?;
            (
                fingerprint,
                st.current_image_source.clone(),
                non_image_layer_data(&st.stack),
                st.current_snapshot_id.clone(),
            )
        };
        let id = if let Some(existing_id) = current_snapshot_id {
            ensure_non_image_layers(&data.layers)?;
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
                    serde_json::to_string(&data).map_err(|e| e.to_string())?,
                ],
            )
            .await
            .map_err(|e| e.to_string())?;
            conn.execute(
                "DELETE FROM edit_version_tombstones WHERE id = ?1",
                [existing_id.as_str()],
            )
            .await
            .map_err(|e| e.to_string())?;
            existing_id
        } else {
            self.persist_snapshot(&fingerprint, source_name.as_deref(), None, None, &data)
                .await?
        };
        self.editor().current_snapshot_id = Some(id.clone());
        Ok(id)
    }
    pub async fn save_new_snapshot(&self) -> Result<String, String> {
        let (fingerprint, source_name, data) = {
            let st = self.editor();
            let fingerprint = st.current_image_hash.clone().ok_or_else(|| {
                "cannot save a snapshot without a loaded image hash".to_string()
            })?;
            (
                fingerprint,
                st.current_image_source.clone(),
                non_image_layer_data(&st.stack),
            )
        };
        let id = self
            .persist_snapshot(&fingerprint, source_name.as_deref(), None, None, &data)
            .await?;
        self.editor().current_snapshot_id = Some(id.clone());
        Ok(id)
    }
    pub async fn list_snapshots_for_file(
        &self,
        fingerprint: &str,
        current_snapshot_id: Option<&str>,
    ) -> Result<Vec<SnapshotInfo>, String> {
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
            .map_err(|e| e.to_string())?;
        let mut snapshots = Vec::new();
        while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
            let id = row.get::<String>(0).map_err(|e| e.to_string())?;
            let created_at = row.get::<i64>(1).map_err(|e| e.to_string())?;
            let peer_origin = row.get::<Option<String>>(2).map_err(|e| e.to_string())?;
            let display_index = row.get::<i64>(3).map_err(|e| e.to_string())?;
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
    ) -> Result<PersistedEditVersion, String> {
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
            .map_err(|e| e.to_string())?;
        let Some(row) = rows.next().await.map_err(|e| e.to_string())? else {
            return Err(format!("unknown snapshot id: {id}"));
        };
        let layers_json = row.get::<String>(0).map_err(|e| e.to_string())?;
        let data = parse_layer_data(&layers_json)?;
        ensure_non_image_layers(&data.layers)?;
        Ok(PersistedEditVersion {
            id: id.to_owned(),
            data,
        })
    }
    /// Save the current edits as a new snapshot and notify the host.
    pub async fn save_snapshot(&self) -> Result<EditSnapshotInfo, String> {
        let id = self.save_new_snapshot().await?;
        let fingerprint = self.editor().current_image_hash.clone();
        self.emit(AppEvent::SnapshotSaved {
            fingerprint,
            id: id.clone(),
        });
        Ok(EditSnapshotInfo { id })
    }
    pub async fn list_snapshots(&self) -> Result<Vec<SnapshotInfo>, String> {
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
    pub async fn load_snapshot(&self, params: LoadSnapshotParams) -> Result<(), String> {
        let fingerprint =
            self.editor().current_image_hash.clone().ok_or_else(|| {
                "cannot load a snapshot without a loaded image".to_string()
            })?;
        let snapshot = self.load_snapshot_by_id(&fingerprint, &params.id).await?;
        let mask_errors = {
            let mut st = self.editor();
            let mask_errors = st.replace_document(
                snapshot.data,
                "cannot load a snapshot without a loaded image",
            )?;
            st.current_snapshot_id = Some(snapshot.id);
            mask_errors
        };
        self.broadcast_layer_stack();
        ensure_masks_restored(mask_errors)
    }
}
