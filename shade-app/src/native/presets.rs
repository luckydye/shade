use crate::editor::presets::bundled_preset_json;
use crate::editor::{ensure_masks_restored, Preset, BUNDLED_PRESETS};
use crate::native::app::App;
use crate::native::events::AppEvent;
use crate::native::snapshots::EditSnapshotInfo;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Debug)]
pub struct PresetInfo {
    pub name: String,
    pub created_at: i64,
    pub source: String,
    pub read_only: bool,
}
#[derive(Serialize, Deserialize)]
pub struct BatchPresetItem {
    pub path: String,
    pub fingerprint: Option<String>,
}

pub fn file_created_at_millis(path: &std::path::Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.created().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
pub fn user_preset_info(name: &str, created_at: i64) -> PresetInfo {
    PresetInfo {
        name: name.trim().to_string(),
        created_at,
        source: "user".to_string(),
        read_only: false,
    }
}

impl App {
    pub fn read_preset_file(&self, name: &str) -> crate::Result<Preset> {
        let path = self.paths.preset_file_path(name)?;
        let json = if path.exists() {
            std::fs::read_to_string(&path).map_err(crate::Error::from)?
        } else if let Some(json) = bundled_preset_json(name.trim()) {
            json.to_string()
        } else {
            return Err(format!("preset not found: {}", name.trim()).into());
        };
        Preset::parse(&json).map_err(crate::Error::from)
    }
    pub fn list_presets(&self) -> crate::Result<Vec<PresetInfo>> {
        let dir = self.paths.presets_dir();
        let mut presets = Vec::new();
        let mut user_names = HashSet::new();
        if dir.exists() {
            for entry in std::fs::read_dir(&dir).map_err(crate::Error::from)? {
                let entry = entry.map_err(crate::Error::from)?;
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                user_names.insert(stem.to_string());
                presets.push(user_preset_info(stem, file_created_at_millis(&path)));
            }
        }
        for (name, _) in BUNDLED_PRESETS {
            if user_names.contains(*name) {
                continue;
            }
            presets.push(PresetInfo {
                name: (*name).to_string(),
                created_at: 0,
                source: "bundled".to_string(),
                read_only: true,
            });
        }
        presets.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(presets)
    }
    pub fn write_preset_json(
        &self,
        name: &str,
        json: &str,
    ) -> crate::Result<std::path::PathBuf> {
        let path = self.paths.preset_file_path(name)?;
        let parent = path
            .parent()
            .ok_or_else(|| format!("invalid preset path: {}", path.display()))?;
        std::fs::create_dir_all(parent).map_err(crate::Error::from)?;
        std::fs::write(&path, json).map_err(crate::Error::from)?;
        Ok(path)
    }
    /// Save the current edits as a user preset.
    pub fn save_preset(&self, name: &str) -> crate::Result<PresetInfo> {
        let file = Preset::from_edit_data(self.editor().doc.edit_data());
        let json = serde_json::to_string_pretty(&file).map_err(crate::Error::from)?;
        let path = self.write_preset_json(name, &json)?;
        self.emit(AppEvent::PresetListChanged);
        Ok(user_preset_info(name, file_created_at_millis(&path)))
    }
    pub fn save_preset_from_json(&self, name: &str, json: &str) -> crate::Result<()> {
        Preset::parse(json).map_err(crate::Error::from)?;
        self.write_preset_json(name, json)?;
        self.emit(AppEvent::PresetListChanged);
        Ok(())
    }
    pub fn get_preset_json(&self, name: &str) -> crate::Result<String> {
        let path = self.paths.preset_file_path(name)?;
        if path.exists() {
            return std::fs::read_to_string(&path).map_err(crate::Error::from);
        }
        bundled_preset_json(name.trim())
            .map(|json| json.to_string())
            .ok_or_else(|| format!("preset not found: {}", name.trim()).into())
    }
    /// The latest edit version of `fingerprint`, as preset JSON.
    pub async fn get_snapshot_preset_json(
        &self,
        fingerprint: &str,
    ) -> crate::Result<Option<String>> {
        let conn = self.library_db_conn().await;
        let mut rows = conn
            .query(
                "SELECT layers_json FROM edit_versions WHERE fingerprint = ?1 ORDER BY created_at DESC LIMIT 1",
                libsql::params![fingerprint],
            )
            .await
            .map_err(crate::Error::from)?;
        let Some(row) = rows.next().await.map_err(crate::Error::from)? else {
            return Ok(None);
        };
        let layers_json: String = row.get::<String>(0).map_err(crate::Error::from)?;
        drop(rows);
        drop(conn);
        // Presets carry their masks and fonts inline.
        let version = self.load_stored_version(String::new(), &layers_json).await?;
        Ok(Some(
            serde_json::to_string(&Preset::from_edit_data(version.data))
                .map_err(crate::Error::from)?,
        ))
    }
    pub fn rename_preset(
        &self,
        old_name: &str,
        new_name: &str,
    ) -> crate::Result<PresetInfo> {
        let old_path = self.paths.preset_file_path(old_name)?;
        let new_path = self.paths.preset_file_path(new_name)?;
        let created_at = file_created_at_millis(&old_path);
        if old_path != new_path {
            if !old_path.exists() {
                if bundled_preset_json(old_name.trim()).is_some() {
                    return Err(format!(
                        "cannot rename bundled preset: {}",
                        old_name.trim()
                    ).into());
                }
                return Err(format!("preset not found: {}", old_name.trim()).into());
            }
            if new_path.exists() {
                return Err(format!("preset already exists: {}", new_name.trim()).into());
            }
            std::fs::rename(&old_path, &new_path).map_err(crate::Error::from)?;
        }
        self.emit(AppEvent::PresetListChanged);
        Ok(user_preset_info(new_name, created_at))
    }
    pub fn delete_preset(&self, name: &str) -> crate::Result<()> {
        let path = self.paths.preset_file_path(name)?;
        if !path.exists() {
            if bundled_preset_json(name.trim()).is_some() {
                return Err(format!("cannot delete bundled preset: {}", name.trim()).into());
            }
            return Err(format!("preset not found: {}", name.trim()).into());
        }
        std::fs::remove_file(&path).map_err(crate::Error::from)?;
        self.emit(AppEvent::PresetListChanged);
        Ok(())
    }
    /// Replace the open document's edits with the preset (persisted in place).
    pub async fn load_preset(&self, name: &str) -> crate::Result<()> {
        self.apply_preset_file(self.read_preset_file(name)?).await
    }
    /// The open document's edits as preset JSON (copy edits).
    pub fn current_preset_json(&self) -> crate::Result<String> {
        let file = Preset::from_edit_data(self.editor().doc.edit_data());
        serde_json::to_string(&file).map_err(crate::Error::from)
    }
    /// Replace the open document's edits with preset JSON (paste edits).
    pub async fn apply_preset_json(&self, json: &str) -> crate::Result<()> {
        self.apply_preset_file(Preset::parse(json).map_err(crate::Error::from)?).await
    }
    pub async fn apply_preset_file(&self, file: Preset) -> crate::Result<()> {
        let mask_errors = self.edit(|st| st.apply_preset(file)).await?;
        ensure_masks_restored(mask_errors)
    }
    /// Replace the open document's edits with the average look, exposure
    /// adapted to the base image. Its own undo step, so it never merges into
    /// the edit before it.
    pub async fn auto_edit(&self) -> crate::Result<()> {
        let mask_errors = self.editor().auto_edit()?;
        self.commit_editor_change_step().await?;
        ensure_masks_restored(mask_errors)
    }
    /// Apply the preset to the open document as a new snapshot.
    pub async fn apply_preset_snapshot(
        &self,
        name: &str,
    ) -> crate::Result<EditSnapshotInfo> {
        let file = self.read_preset_file(name)?;
        let mask_errors = self.editor().apply_preset(file)?;
        let id = self.save_new_snapshot().await?;
        self.broadcast_layer_stack();
        ensure_masks_restored(mask_errors)?;
        Ok(EditSnapshotInfo { id })
    }
    /// Persist the preset as a new snapshot for each item. Returns the count.
    pub async fn batch_apply_preset_snapshot(
        &self,
        items: Vec<BatchPresetItem>,
        name: &str,
    ) -> crate::Result<u32> {
        let data = self.read_preset_file(name)?.to_edit_data();
        let mut count = 0u32;
        for item in items {
            let fingerprint = match item.fingerprint {
                Some(hash) => hash,
                // Peer pictures are identified by the fingerprint of their bytes.
                None if item.path.starts_with("peer://") => {
                    let bytes = self.load_peer_media_bytes(&item.path).await?;
                    shade_io::fingerprint_from_bytes(&bytes).to_hex()
                }
                None => {
                    if item.path.starts_with("s3://") || item.path.starts_with("ccapi://")
                    {
                        return Err(format!(
                            "remote items must arrive with fingerprint populated: {}",
                            item.path
                        ).into());
                    }
                    shade_io::fingerprint_local(std::path::Path::new(&item.path))
                        .map_err(|e| crate::Error::ShadeIo(e.into()))?
                        .fingerprint
                        .to_hex()
                }
            };
            let source_name = crate::media::media_source_name(&item.path);
            self.persist_snapshot(&fingerprint, Some(source_name), None, None, data.clone())
                .await?;
            count += 1;
        }
        self.emit(AppEvent::BatchCompleted {
            kind: "apply_preset_snapshot".to_string(),
            count,
        });
        Ok(count)
    }
}
