//! Edits in the library DB: `edit_versions` rows stay JSON, their binary data
//! (added image layers, brush and subject mask PNGs, uploaded fonts) lives in
//! the content-addressed `edit_assets` table. In memory, in presets and on the
//! clipboard, edits keep that data inline; only stored rows refer to assets.

use crate::editor::{parse_layer_data, EditData, PersistedEditVersion};
use crate::native::app::App;
use shade_io::edit_assets::{
    asset_hash, get_edit_assets, has_edit_asset, put_edit_asset, EditAsset,
};
use shade_io::p2p::LocalPeerDiscovery;
use shade_lib::{FloatImage, MaskParams};
use std::collections::HashMap;
use std::sync::Arc;

/// Binary data moved out of an edit for storage.
pub struct ExtractedAsset {
    pub hash: String,
    pub bytes: Vec<u8>,
}

/// Move brush/subject mask PNGs and uploaded font files out of `data`,
/// recording their hashes in `mask_assets` / `font_assets`. Added image
/// layers already refer to their asset.
pub fn extract_assets(data: &mut EditData) -> Vec<ExtractedAsset> {
    let mut assets = Vec::new();
    for (id, params) in data.mask_params.iter_mut() {
        let (MaskParams::Brush { pixels, .. } | MaskParams::Subject { pixels, .. }) = params
        else {
            continue;
        };
        if pixels.is_empty() {
            continue;
        }
        let bytes = std::mem::take(pixels);
        let hash = asset_hash(&bytes);
        data.mask_assets.insert(*id, hash.clone());
        assets.push(ExtractedAsset { hash, bytes });
    }
    for (id, font) in data.fonts.iter_mut() {
        // System fonts are never serialized with their bytes.
        if font.system || font.blob.is_empty() {
            continue;
        }
        let bytes = font.blob.to_vec();
        let hash = asset_hash(&bytes);
        font.blob = Arc::new(Vec::new());
        data.font_assets.insert(*id, hash.clone());
        assets.push(ExtractedAsset { hash, bytes });
    }
    assets
}

/// Every asset hash `data` refers to: moved-out masks and fonts, added image
/// layers.
pub fn referenced_assets(data: &EditData) -> Vec<String> {
    let mut hashes: Vec<String> = data
        .mask_assets
        .values()
        .chain(data.font_assets.values())
        .cloned()
        .chain(data.image_layer_assets().into_iter().map(|(_, hash)| hash))
        .collect();
    hashes.sort();
    hashes.dedup();
    hashes
}

/// Put moved-out masks and fonts back from `assets`. Returns one error per
/// missing asset: a missing mask becomes an empty mask (its layer shows
/// nowhere rather than everywhere), a missing font falls back to the default.
pub fn restore_assets(
    data: &mut EditData,
    assets: &HashMap<String, EditAsset>,
) -> Vec<String> {
    let mut errors = Vec::new();
    for (id, hash) in std::mem::take(&mut data.mask_assets) {
        let Some(
            MaskParams::Brush {
                width,
                height,
                pixels,
            }
            | MaskParams::Subject {
                width,
                height,
                pixels,
            },
        ) = data.mask_params.get_mut(&id)
        else {
            continue;
        };
        *pixels = match assets.get(&hash) {
            Some(asset) => asset.bytes.clone(),
            None => {
                errors.push(format!("mask {id} is missing its data ({hash})"));
                shade_lib::MaskData::new_empty(*width, *height).encode_png()
            }
        };
    }
    for (id, hash) in std::mem::take(&mut data.font_assets) {
        match assets.get(&hash) {
            Some(asset) => {
                if let Some(font) = data.fonts.get_mut(&id) {
                    font.blob = Arc::new(asset.bytes.clone());
                }
            }
            None => {
                if let Some(font) = data.fonts.remove(&id) {
                    errors.push(format!("font \"{}\" is missing its data ({hash})", font.family));
                }
            }
        }
    }
    errors
}

/// Stand-in for an image layer whose asset is missing: one transparent pixel,
/// so the document renders and the layer keeps its reference when saved.
fn missing_image_placeholder() -> FloatImage {
    FloatImage {
        pixels: vec![0.0; 4].into(),
        width: 1,
        height: 1,
    }
}

async fn decode_asset_image(asset: &EditAsset) -> Result<FloatImage, String> {
    let (bytes, name) = (asset.bytes.clone(), asset.name.clone());
    tokio::task::spawn_blocking(move || {
        shade_io::decode_image_bytes_with_info(&bytes, name.as_deref())
            .map(|(image, _)| image)
    })
    .await
    .map_err(|e| e.to_string())?
}

impl App {
    /// `data` as an `edit_versions` row: its binary data goes to edit assets.
    pub async fn store_layer_data(&self, mut data: EditData) -> Result<String, String> {
        data.ensure_no_base_image().map_err(|e| e.to_string())?;
        let assets = extract_assets(&mut data);
        let json = serde_json::to_string(&data).map_err(|e| e.to_string())?;
        let conn = self.library_db_conn().await;
        for asset in assets {
            // Most autosaves store what is stored already; skip the copy.
            if !has_edit_asset(&conn, &asset.hash).await? {
                put_edit_asset(&conn, &asset.hash, &asset.bytes, None).await?;
            }
        }
        Ok(json)
    }

    /// Parse an `edit_versions` row and load the edit assets it refers to,
    /// decoding added image layers. Missing assets are reported in
    /// `asset_errors`, not failed on, so the rest of the edit still opens.
    pub async fn load_stored_version(
        &self,
        id: String,
        layers_json: &str,
    ) -> Result<PersistedEditVersion, String> {
        let mut data = parse_layer_data(layers_json)?;
        data.ensure_no_base_image().map_err(|e| e.to_string())?;
        let hashes = referenced_assets(&data);
        let assets = {
            let conn = self.library_db_conn().await;
            get_edit_assets(&conn, hashes.iter().map(String::as_str)).await?
        };
        let mut errors = restore_assets(&mut data, &assets);
        let mut images = HashMap::new();
        for (texture_id, hash) in data.image_layer_assets() {
            // The open document may hold these pixels already.
            let cached = self.editor().image_sources.get(&texture_id).cloned();
            if let Some(image) = cached {
                images.insert(texture_id, image);
                continue;
            }
            let image = match assets.get(&hash) {
                Some(asset) => decode_asset_image(asset).await.unwrap_or_else(|error| {
                    errors.push(format!("image layer could not be decoded: {error}"));
                    missing_image_placeholder()
                }),
                None => {
                    errors.push(format!("image layer is missing its data ({hash})"));
                    missing_image_placeholder()
                }
            };
            images.insert(texture_id, image);
        }
        Ok(PersistedEditVersion {
            id,
            data,
            images,
            asset_errors: errors,
        })
    }

    /// Decode and store an image file as an edit asset. Returns its hash and
    /// pixels in the working space.
    pub async fn store_image_asset(
        &self,
        bytes: Vec<u8>,
        name: Option<String>,
    ) -> Result<(String, FloatImage), String> {
        let hash = asset_hash(&bytes);
        let asset = EditAsset { bytes, name };
        let image = decode_asset_image(&asset).await?;
        let conn = self.library_db_conn().await;
        put_edit_asset(&conn, &hash, &asset.bytes, asset.name.as_deref()).await?;
        Ok((hash, image))
    }

    /// Add the encoded image `bytes` (e.g. a picked or dropped file named
    /// `file_name`) as an image layer on top of the open document. The file is
    /// stored with the edit. Returns the new layer's index.
    pub async fn add_image_layer(
        &self,
        bytes: Vec<u8>,
        file_name: Option<String>,
    ) -> Result<shade_lib::LayerId, String> {
        let (hash, image) = self.store_image_asset(bytes, file_name.clone()).await?;
        let name = file_name.map(|name| {
            std::path::Path::new(&name)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or(name)
        });
        self.edit(|st| st.add_image_layer(hash, image, name)).await
    }

    /// Fetch the assets a peer's edit row refers to that are not stored here.
    pub async fn fetch_missing_peer_assets(
        &self,
        p2p: &LocalPeerDiscovery,
        peer_endpoint_id: &str,
        data: &EditData,
    ) -> Result<(), String> {
        for hash in referenced_assets(data) {
            let stored = has_edit_asset(&*self.library_db_conn().await, &hash).await?;
            if stored {
                continue;
            }
            let asset = p2p
                .get_peer_edit_asset(peer_endpoint_id, &hash)
                .await
                .map_err(|e| e.to_string())?;
            if asset_hash(&asset.bytes) != hash {
                return Err(format!("peer sent wrong data for edit asset {hash}"));
            }
            let conn = self.library_db_conn().await;
            put_edit_asset(&conn, &hash, &asset.bytes, asset.name.as_deref()).await?;
        }
        Ok(())
    }

    /// An edit asset, served to peers.
    pub async fn get_edit_asset(&self, hash: &str) -> Result<EditAsset, String> {
        let conn = self.library_db_conn().await;
        get_edit_assets(&conn, [hash])
            .await?
            .remove(hash)
            .ok_or_else(|| format!("edit asset not found: {hash}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shade_lib::document::{Document, Edit, NewMask};
    use shade_lib::{LayerStack, MaskData};

    fn stack_with_mask_and_font() -> LayerStack {
        let mut doc = Document::with_base_image(1, 4, 4);
        let adjustment = doc
            .apply(Edit::AddAdjustmentLayer { ops: Vec::new() })
            .unwrap()
            .expect("adding a layer returns its id");
        doc.apply(Edit::SetMask {
            layer: adjustment,
            mask: NewMask::Brush,
        })
        .unwrap();
        doc.apply(Edit::StampBrush {
            layer: adjustment,
            cx: 2.0,
            cy: 2.0,
            radius: 1.0,
            softness: 0.5,
            erase: false,
        })
        .unwrap();
        let font = doc.add_font("Uploaded", b"font-bytes".to_vec());
        doc.apply(Edit::AddTextLayer {
            content: "hi".into(),
            font_id: font,
            size_px: 12.0,
        })
        .unwrap();
        doc.stack().clone()
    }

    #[test]
    fn extract_then_restore_round_trips_masks_and_fonts() {
        let original = stack_with_mask_and_font().edit_data();
        let mut stored = stack_with_mask_and_font().edit_data();
        let assets = extract_assets(&mut stored);
        assert_eq!(assets.len(), 2, "one mask and one font move out");
        assert!(stored.fonts.values().all(|font| font.blob.is_empty()));
        assert!(stored.mask_params.values().all(|params| matches!(
            params,
            MaskParams::Brush { pixels, .. } if pixels.is_empty()
        )));
        let json = serde_json::to_string(&stored).unwrap();

        let mut loaded = parse_layer_data(&json).unwrap();
        assert_eq!(referenced_assets(&loaded).len(), 2);
        let by_hash = assets
            .into_iter()
            .map(|a| (a.hash, EditAsset { bytes: a.bytes, name: None }))
            .collect();
        assert!(restore_assets(&mut loaded, &by_hash).is_empty());
        assert_eq!(
            serde_json::to_value(&loaded).unwrap(),
            serde_json::to_value(&original).unwrap()
        );
    }

    #[test]
    fn missing_assets_become_empty_mask_and_dropped_font() {
        let mut stored = stack_with_mask_and_font().edit_data();
        extract_assets(&mut stored);
        let errors = restore_assets(&mut stored, &HashMap::new());
        assert_eq!(errors.len(), 2);
        assert!(stored.fonts.is_empty());
        let Some(MaskParams::Brush { pixels, .. }) = stored.mask_params.values().next() else {
            panic!("expected the brush mask params");
        };
        let empty = MaskData::decode_png(pixels, 4, 4).unwrap();
        assert!(empty.pixels.iter().all(|&p| p == 0));
    }
}
