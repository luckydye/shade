use crate::editor::{
    ensure_masks_restored, EditorState, LayerInfoResponse, PersistedEditVersion,
};
use crate::native::app::{App, SUPERSEDED_IMAGE_LOAD_ERROR};
use crate::native::events::AppEvent;
use std::path::PathBuf;

impl App {
    /// Swap the decoded image into the editor unless a newer open request
    /// superseded `open_request_id`, restore its persisted edits, broadcast.
    pub fn install_opened_image(
        &self,
        open_request_id: u64,
        fingerprint: String,
        source_name: Option<String>,
        persisted: Option<PersistedEditVersion>,
        replace: impl FnOnce(&mut EditorState) -> LayerInfoResponse,
    ) -> Result<LayerInfoResponse, String> {
        let (response, mask_errors) = {
            let mut st = self.editor();
            if !st.is_current_open_request(open_request_id) {
                return Err(SUPERSEDED_IMAGE_LOAD_ERROR.into());
            }
            let mut response = replace(&mut st);
            let mask_errors = st.restore_persisted_layers(
                fingerprint.clone(),
                source_name.clone(),
                persisted,
            )?;
            let st = &mut *st;
            st.history.reset(&st.stack);
            response.fingerprint = Some(fingerprint);
            (response, mask_errors)
        };
        self.emit(AppEvent::ImageOpened {
            info: response.clone(),
            source_name,
        });
        self.broadcast_layer_stack();
        ensure_masks_restored(mask_errors)?;
        Ok(response)
    }

    /// Best-effort pull of peers' snapshots for `fingerprint`.
    pub async fn sync_snapshots_from_peers(&self, fingerprint: &str) {
        if let Some(peer) = self.p2p.get() {
            let _ = self
                .sync_snapshots_from_all_peers_for_fingerprint(peer, fingerprint)
                .await;
        }
    }

    pub async fn open_image(&self, path: &str) -> Result<LayerInfoResponse, String> {
        let open_request_id = self.editor().begin_open_request();
        let opened = self.open_source_image(path, true).await?;
        let fingerprint = opened.fingerprint;
        if let Some(source_name) = opened.source_name.as_deref() {
            self.register_image_source(&fingerprint, Some(source_name))
                .await?;
        }
        self.sync_snapshots_from_peers(&fingerprint).await;
        let persisted = self
            .load_latest_edit_version_for(&fingerprint, opened.source_name.as_deref())
            .await?;
        let image = opened.image;
        let bit_depth = opened.info.bit_depth;
        self.install_opened_image(
            open_request_id,
            fingerprint,
            opened.source_name,
            persisted,
            |st| {
                st.replace_with_linear_image(
                    image.pixels.to_vec(),
                    image.width,
                    image.height,
                    bit_depth,
                )
            },
        )
    }

    /// Open encoded image bytes (e.g. a dropped file).
    pub async fn open_image_encoded_bytes(
        &self,
        bytes: Vec<u8>,
        file_name: Option<String>,
    ) -> Result<LayerInfoResponse, String> {
        let open_request_id = self.editor().begin_open_request();
        let fingerprint = shade_io::fingerprint_from_bytes(&bytes).to_hex();
        if let Some(file_name) = file_name.as_deref() {
            self.register_image_source(&fingerprint, Some(file_name))
                .await?;
        }
        self.sync_snapshots_from_peers(&fingerprint).await;
        let persisted = self.load_latest_edit_version(&fingerprint).await?;
        let file_name_clone = file_name.clone();
        let (image, info) = tokio::task::spawn_blocking(move || {
            shade_io::decode_image_bytes_with_info(&bytes, file_name_clone.as_deref())
        })
        .await
        .map_err(|e| e.to_string())??;
        self.install_opened_image(
            open_request_id,
            fingerprint,
            file_name,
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

    /// Open raw sRGB-encoded RGBA8 pixels decoded by the host.
    pub async fn open_image_bytes(
        &self,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
    ) -> Result<LayerInfoResponse, String> {
        let open_request_id = self.editor().begin_open_request();
        if pixels.len() != (width * height * 4) as usize {
            return Err(format!(
                "pixel buffer size mismatch: expected {}, got {}",
                width * height * 4,
                pixels.len()
            ));
        }
        let fingerprint = shade_io::fingerprint_from_bytes(&pixels).to_hex();
        self.sync_snapshots_from_peers(&fingerprint).await;
        let persisted = self.load_latest_edit_version(&fingerprint).await?;
        self.install_opened_image(open_request_id, fingerprint, None, persisted, |st| {
            st.replace_with_image(
                pixels
                    .into_iter()
                    .map(|channel| channel as f32 / 255.0)
                    .collect(),
                width,
                height,
                "8-bit".into(),
                shade_lib::ColorSpace::Srgb,
            )
        })
    }

    /// Render the open document at export resolution and save it to `path`
    /// (.png / .jpg / .jpeg).
    pub async fn export_image(&self, path: &str) -> Result<(), String> {
        let export_path = PathBuf::from(path);
        let ext = export_path
            .extension()
            .and_then(|segment| segment.to_str())
            .map(|segment| segment.to_lowercase())
            .ok_or_else(|| "export path must end in .png, .jpg, or .jpeg".to_string())?;
        if ext != "png" && ext != "jpg" && ext != "jpeg" {
            return Err("export format must be png, jpg, or jpeg".into());
        }
        let (stack, sources, canvas_width, canvas_height) =
            self.editor().render_state()?;
        let (pixels, width, height) = self
            .render_export(stack, sources, canvas_width, canvas_height)
            .await?;
        tokio::task::spawn_blocking(move || {
            shade_io::save_image(&export_path, &pixels, width, height)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
