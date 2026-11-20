use crate::editor::{build_persisted_layer_stack, texture_id_for_fingerprint};
use crate::native::app::App;
use crate::native::peer_sync::delete_edit_version;
use crate::native::events::AppEvent;
use serde::{Deserialize, Serialize};
use shade_lib::LayerStack;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Serialize, Deserialize)]
pub struct BatchExportItem {
    pub path: String,
    pub fingerprint: Option<String>,
    pub name: String,
}

/// `base_path`, or the first free `<stem>_<n>.<ext>` next to it.
pub fn resolve_unique_export_path(base_path: &Path) -> PathBuf {
    if !base_path.exists() {
        return base_path.to_path_buf();
    }
    let stem = base_path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = base_path.extension().unwrap_or_default().to_string_lossy();
    let parent = base_path.parent().unwrap_or(Path::new(""));
    let mut i = 1;
    loop {
        let name = if ext.is_empty() {
            format!("{}_{}", stem, i)
        } else {
            format!("{}_{}.{}", stem, i, ext)
        };
        let candidate = parent.join(&name);
        if !candidate.exists() {
            return candidate;
        }
        i += 1;
    }
}

impl App {
    /// Delete all edit versions of the given sources. Returns the number of
    /// images cleared.
    pub async fn batch_clear_edits(&self, paths: Vec<String>) -> Result<u32, String> {
        let conn = self.library_db_conn().await;
        let now = shade_io::media_metadata::unix_timestamp_millis()?;
        let mut count = 0u32;
        for path in paths {
            let mut rows = conn
                .query(
                    "SELECT ev.id, ev.fingerprint FROM images i
                     JOIN edit_versions ev ON ev.fingerprint = i.fingerprint
                     WHERE i.source_name = ?1",
                    [path],
                )
                .await
                .map_err(|e| e.to_string())?;
            let mut versions: Vec<(String, String)> = Vec::new();
            while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
                versions.push((
                    row.get(0).map_err(|e| e.to_string())?,
                    row.get(1).map_err(|e| e.to_string())?,
                ));
            }
            if !versions.is_empty() {
                count += 1;
            }
            for (id, fingerprint) in versions {
                delete_edit_version(&conn, &id, &fingerprint, now).await?;
            }
        }
        drop(conn);
        self.emit(AppEvent::BatchCompleted {
            kind: "clear_edits".to_string(),
            count,
        });
        Ok(count)
    }

    /// Render each item with its latest edits and save `<name>.jpg` into
    /// `target_dir`. Progress rides `BatchExportProgress`.
    pub async fn batch_export_images(
        &self,
        items: Vec<BatchExportItem>,
        target_dir: &str,
    ) -> Result<Vec<PathBuf>, String> {
        let target_path = PathBuf::from(target_dir);
        if !target_path.is_dir() {
            return Err("target directory does not exist".into());
        }
        let total = items.len() as u32;
        let mut exported = Vec::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            self.emit(AppEvent::BatchExportProgress {
                current: i as u32,
                total,
                name: item.name.clone(),
                error: None,
            });
            let opened = self.open_source_image(&item.path, false).await?;
            let fingerprint = item
                .fingerprint
                .unwrap_or_else(|| opened.fingerprint.clone());
            let persisted = self
                .load_latest_edit_version_for(&fingerprint, opened.source_name.as_deref())
                .await?;
            let texture_id = texture_id_for_fingerprint(&fingerprint)?;
            let canvas_width = opened.image.width;
            let canvas_height = opened.image.height;
            let stack = match persisted {
                Some(p) => build_persisted_layer_stack(
                    texture_id,
                    canvas_width,
                    canvas_height,
                    &p,
                )?,
                None => {
                    let mut stack = LayerStack::new();
                    stack.add_image_layer(texture_id, canvas_width, canvas_height);
                    stack
                }
            };
            let sources = Arc::new(std::collections::HashMap::from([(
                texture_id,
                opened.image,
            )]));
            let (pixels, width, height) = self
                .render_export(stack, sources, canvas_width, canvas_height)
                .await?;
            let file_stem = Path::new(&item.name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| item.name.clone());
            let final_path = resolve_unique_export_path(
                &target_path.join(format!("{}.jpg", file_stem)),
            );
            let saved_path = final_path.clone();
            tokio::task::spawn_blocking(move || {
                shade_io::save_image(&saved_path, &pixels, width, height)
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??;
            exported.push(final_path);
        }
        self.emit(AppEvent::BatchExportProgress {
            current: total,
            total,
            name: String::new(),
            error: None,
        });
        self.emit(AppEvent::BatchCompleted {
            kind: "export_images".to_string(),
            count: exported.len() as u32,
        });
        Ok(exported)
    }
}
