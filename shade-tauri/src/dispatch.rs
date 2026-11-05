//! Tauri commands: thin adapters from IPC payloads to [`shade_app::App`].

use crate::channel_protocol::{
    ChannelMessage, MutationRequest, ReadMessage, ReadRequest,
};
use crate::AppState;
use serde::Serialize;
use shade_app::editor::{
    AddFontParams, AddTextLayerParams, CreateBrushMaskParams, DeleteLayerParams,
    GetMaskThumbnailParams, LayerInfoResponse, LayerOpacityParams, LayerVisibility,
    MaskThumbnail, MoveLayerParams, RemoveMaskParams, RenameLayerParams,
    SetArtboardBackgroundParams, SetFrameParams, SetImageTransformParams,
    SetTextTransformParams, UpdateTextContentParams,
};
use shade_app::preview::ArtboardViewport;
use shade_app::{App, PreviewFrameKind, PreviewQuality};

pub fn read_value<T: Serialize>(
    kind: &'static str,
    result: Result<T, String>,
) -> Result<(&'static str, serde_json::Value), String> {
    let value = serde_json::to_value(result?).map_err(|e| e.to_string())?;
    Ok((kind, value))
}

pub fn send_read(
    coord: &tauri::State<'_, crate::CoordinationChannelService>,
    message: ReadMessage,
) {
    coord.0.send(ChannelMessage::Read(message));
}

pub async fn run_read(
    app: &App,
    request: ReadRequest,
) -> Result<(&'static str, serde_json::Value), String> {
    use ReadRequest as R;
    match request {
        R::ListLibraryImages { .. } => unreachable!("streamed by dispatch_read"),
        R::ListPictures => read_value(
            "pictures",
            app.load_picture_entries()
                .map(|pictures| pictures.into_iter().map(|p| p.id).collect::<Vec<_>>()),
        ),
        R::ListMediaLibraries => {
            read_value("media_libraries", app.list_media_libraries().await)
        }
        R::ListMediaRatings { fingerprints } => read_value(
            "media_ratings",
            shade_io::media_metadata::load_media_ratings_map(
                &*app.library_db_conn().await,
                &fingerprints,
            )
            .await,
        ),
        R::ListPresets => read_value("presets", app.list_presets()),
        R::ListSnapshots => read_value("snapshots", app.list_snapshots().await),
        R::ListCollections { library_id } => read_value(
            "collections",
            shade_io::list_collections(&*app.library_db_conn().await, &library_id).await,
        ),
        R::ListCollectionItems { collection_id } => read_value(
            "collection_items",
            shade_io::list_collection_items(
                &*app.library_db_conn().await,
                &collection_id,
            )
            .await,
        ),
        R::ListPeerPictures { peer_endpoint_id } => read_value(
            "peer_pictures",
            app.list_peer_pictures(&peer_endpoint_id).await,
        ),
        R::GetLocalPeerDiscoverySnapshot => read_value(
            "local_peer_discovery_snapshot",
            app.get_local_peer_discovery_snapshot().await,
        ),
        R::GetS3MediaLibrary { library_id } => {
            read_value("s3_media_library", app.get_s3_media_library(&library_id))
        }
        R::GetPresetJson { name } => {
            read_value("preset_json", app.get_preset_json(&name))
        }
        R::GetSnapshotPresetJson { fingerprint } => read_value(
            "snapshot_preset_json",
            app.get_snapshot_preset_json(&fingerprint).await,
        ),
        R::GetPeerAwareness { peer_endpoint_id } => read_value(
            "peer_awareness",
            app.get_peer_awareness(&peer_endpoint_id).await,
        ),
        R::GetStackSnapshot => {
            read_value("stack_snapshot", app.editor().stack_snapshot_json())
        }
        R::SyncPeerSnapshots {
            peer_endpoint_id,
            fingerprint,
        } => read_value(
            "sync_peer_snapshots_result",
            app.sync_peer_snapshots(&peer_endpoint_id, &fingerprint)
                .await,
        ),
        R::SyncPeerThumbnails { peer_endpoint_id } => read_value(
            "sync_peer_thumbnails_result",
            app.sync_peer_thumbnails(&peer_endpoint_id).await,
        ),
        R::ListFonts => read_value("fonts", Ok::<_, String>(app.editor().list_fonts())),
    }
}

/// Single JS → Rust read dispatcher. The result is pushed back over the
/// coordination channel as `ReadResponse` keyed by `read_id`; failures land as
/// `ReadFailed`. `ListLibraryImages` streams in chunks.
#[tauri::command]
pub async fn dispatch_read(
    read_id: u32,
    request: ReadRequest,
    app: tauri::State<'_, AppState>,
    coord: tauri::State<'_, crate::CoordinationChannelService>,
) -> Result<(), String> {
    if let ReadRequest::ListLibraryImages { library_id } = &request {
        let outcome = async {
            const CHUNK_SIZE: usize = 256;
            let items = app.0.list_library_images(library_id).await?.items;
            let chunk =
                |value: serde_json::Value, done: bool| ReadMessage::ReadResponse {
                    read_id,
                    kind: "library_images_chunk".to_string(),
                    value,
                    done,
                };
            if items.is_empty() {
                send_read(&coord, chunk(serde_json::Value::Array(Vec::new()), true));
            }
            let mut chunks = items.chunks(CHUNK_SIZE).peekable();
            while let Some(items) = chunks.next() {
                let value = serde_json::to_value(items).map_err(|e| e.to_string())?;
                send_read(&coord, chunk(value, chunks.peek().is_none()));
            }
            Ok::<(), String>(())
        }
        .await;
        if let Err(message) = outcome {
            send_read(&coord, ReadMessage::ReadFailed { read_id, message });
        }
        return Ok(());
    }
    let message = match run_read(&app.0, request).await {
        Ok((kind, value)) => ReadMessage::ReadResponse {
            read_id,
            kind: kind.to_string(),
            value,
            done: true,
        },
        Err(message) => ReadMessage::ReadFailed { read_id, message },
    };
    send_read(&coord, message);
    Ok(())
}

pub fn parse<T: serde::de::DeserializeOwned>(
    what: &str,
    value: serde_json::Value,
) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("{what}: invalid params: {e}"))
}

/// Single JS → Rust mutation dispatcher. Notifications (layer-stack
/// snapshots, list-changed events, batch completion) are emitted by the core.
#[tauri::command]
pub async fn dispatch_mutation(
    request: MutationRequest,
    app: tauri::State<'_, AppState>,
) -> Result<(), String> {
    use MutationRequest as M;
    let app = &app.0;
    match request {
        M::AddLayer { kind } => {
            app.edit(|st| st.add_layer(&kind)).await?;
        }
        M::DeleteLayer { idx } => {
            app.edit(|st| st.delete_layer(DeleteLayerParams { layer_idx: idx }))
                .await?;
        }
        M::MoveLayer { from, to } => {
            let moved = app.editor().move_layer(MoveLayerParams {
                from_idx: from,
                to_idx: to,
            })?;
            if moved.is_some() {
                app.commit_editor_change().await?;
            }
        }
        M::SetLayerVisible { idx, visible } => {
            app.edit(|st| {
                st.set_layer_visible(LayerVisibility {
                    layer_idx: idx,
                    visible,
                })
            })
            .await?;
        }
        M::SetLayerOpacity { idx, opacity } => {
            app.edit(|st| {
                st.set_layer_opacity(LayerOpacityParams {
                    layer_idx: idx,
                    opacity,
                })
            })
            .await?;
        }
        M::RenameLayer { idx, name } => {
            app.edit(|st| {
                st.rename_layer(RenameLayerParams {
                    layer_idx: idx,
                    name,
                })
            })
            .await?;
        }
        M::ReplaceStack { layers_json } => {
            app.editor().replace_stack(&layers_json)?;
            app.broadcast_layer_stack();
        }
        M::ApplyEdit(value) => {
            let params = parse("apply_edit", value)?;
            app.edit(|st| st.apply_edit(params)).await?;
        }
        M::ApplyGradientMask(value) => {
            let params = parse("apply_gradient_mask", value)?;
            app.edit(|st| st.apply_gradient_mask(params)).await?;
        }
        M::RemoveMask { idx } => {
            app.edit(|st| st.remove_mask(RemoveMaskParams { layer_idx: idx }))
                .await?;
        }
        M::CreateBrushMask { idx } => {
            app.edit(|st| st.create_brush_mask(CreateBrushMaskParams { layer_idx: idx }))
                .await?;
        }
        M::StampBrushMask(value) => {
            // Strokes change mask pixels only; no persist / broadcast per stroke.
            app.editor()
                .stamp_brush_mask(parse("stamp_brush_mask", value)?)?;
        }
        M::LoadSnapshot { id } => {
            app.load_snapshot(shade_app::snapshots::LoadSnapshotParams { id })
                .await?;
        }
        M::LoadPreset { name } => app.load_preset(&name).await?,
        M::ApplyPresetSnapshot { name } => {
            app.apply_preset_snapshot(&name).await?;
        }
        M::AddTextLayer {
            content,
            font_id,
            size_px,
        } => {
            app.edit(|st| {
                Ok(st.add_text_layer(AddTextLayerParams {
                    content,
                    font_id,
                    size_px,
                }))
            })
            .await?;
        }
        M::UpdateTextContent { layer_idx, content } => {
            app.edit(|st| {
                st.update_text_content(UpdateTextContentParams { layer_idx, content })
            })
            .await?;
        }
        M::UpdateTextStyle(value) => {
            let params = parse("update_text_style", value)?;
            app.edit(|st| st.update_text_style(params)).await?;
        }
        M::SetTextTransform {
            layer_idx,
            tx,
            ty,
            scale_x,
            scale_y,
            rotation,
        } => {
            app.edit(|st| {
                st.set_text_transform(SetTextTransformParams {
                    layer_idx,
                    tx,
                    ty,
                    scale_x,
                    scale_y,
                    rotation,
                })
            })
            .await?;
        }
        M::SetImageTransform {
            layer_idx,
            tx,
            ty,
            scale_x,
            scale_y,
            rotation,
        } => {
            app.edit(|st| {
                st.set_image_transform(SetImageTransformParams {
                    layer_idx,
                    tx,
                    ty,
                    scale_x,
                    scale_y,
                    rotation,
                })
            })
            .await?;
        }
        M::SetFrame {
            x,
            y,
            width,
            height,
        } => {
            app.edit(|st| {
                st.set_frame(SetFrameParams {
                    x,
                    y,
                    width,
                    height,
                })
            })
            .await?;
        }
        M::SetArtboardBackground { color } => {
            app.edit(|st| {
                st.set_artboard_background(SetArtboardBackgroundParams { color })
            })
            .await?;
        }
        M::AddFont { family, bytes } => {
            app.edit(|st| Ok(st.add_font(AddFontParams { family, bytes })))
                .await?;
        }
        M::PruneUnusedFonts => {
            if app.editor().stack.remove_unused_fonts() > 0 {
                app.commit_editor_change().await?;
            }
        }
        M::SetMediaRating {
            fingerprint,
            rating,
        } => app.set_media_rating(fingerprint, rating).await?,
        M::SetMediaTags { fingerprint, tags } => {
            app.set_media_tags(fingerprint, tags).await?
        }
        M::ApplyPeerMetadata {
            peer_endpoint_id,
            fingerprints,
        } => {
            app.apply_peer_metadata(&peer_endpoint_id, fingerprints)
                .await?;
        }
        M::SavePreset { name } => {
            app.save_preset(&name)?;
        }
        M::SavePresetFromJson { name, json } => {
            app.save_preset_from_json(&name, &json)?
        }
        M::RenamePreset { old_name, new_name } => {
            app.rename_preset(&old_name, &new_name)?;
        }
        M::DeletePreset { name } => app.delete_preset(&name)?,
        M::CreateCollection { library_id, name } => {
            app.create_collection(&library_id, &name).await?;
        }
        M::RenameCollection {
            collection_id,
            name,
        } => app.rename_collection(collection_id, &name).await?,
        M::DeleteCollection { collection_id } => {
            app.delete_collection(&collection_id).await?
        }
        M::ReorderCollection {
            collection_id,
            new_position,
        } => app.reorder_collection(&collection_id, new_position).await?,
        M::AddToCollection {
            collection_id,
            fingerprints,
        } => app.add_to_collection(collection_id, fingerprints).await?,
        M::RemoveFromCollection {
            collection_id,
            fingerprints,
        } => {
            app.remove_from_collection(collection_id, fingerprints)
                .await?
        }
        M::BatchApplyPresetSnapshot { items, name } => {
            let items = serde_json::from_value(items).map_err(|e| {
                format!("batch_apply_preset_snapshot: invalid items: {e}")
            })?;
            app.batch_apply_preset_snapshot(items, &name).await?;
        }
        M::BatchClearEdits { paths } => {
            app.batch_clear_edits(paths).await?;
        }
        M::BatchExportImages { items, target_dir } => {
            let items = serde_json::from_value(items)
                .map_err(|e| format!("batch_export_images: invalid items: {e}"))?;
            app.batch_export_images(items, &target_dir).await?;
        }
        M::AddMediaLibrary { path } => {
            app.add_media_library(&path).await?;
        }
        M::AddS3MediaLibrary { params } => {
            app.add_s3_media_library(parse("add_s3_media_library", params)?)
                .await?;
        }
        M::UpdateS3MediaLibrary { library_id, params } => {
            app.update_s3_media_library(
                &library_id,
                parse("update_s3_media_library", params)?,
            )
            .await?;
        }
        M::SaveSnapshot => {
            app.save_snapshot().await?;
        }
        M::SetMediaLibraryOrder { library_order } => {
            app.set_media_library_order(library_order)?
        }
        M::SetLibraryMode {
            library_id,
            mode,
            sync_target,
        } => app.set_library_mode(library_id, &mode, sync_target)?,
        M::RefreshLibraryIndex { library_id } => {
            app.refresh_library_index(&library_id).await?
        }
        M::DeleteMediaLibraryItem { path } => {
            app.delete_media_library_item(&path).await?
        }
        M::RemoveMediaLibrary { id } => app.remove_media_library(&id).await?,
        M::UploadMediaLibraryUrl {
            library_id,
            url,
            file_name,
        } => {
            app.upload_media_library_url(&library_id, &url, &file_name)
                .await?
        }
        M::UploadMediaLibraryFile {
            library_id,
            file_name,
            bytes,
            modified_at,
            append_timestamp_on_conflict,
        } => {
            app.upload_media_library_file(
                &library_id,
                &file_name,
                bytes,
                modified_at,
                append_timestamp_on_conflict,
            )
            .await?
        }
        M::UploadMediaLibraryPath { library_id, path } => {
            app.upload_media_library_path(&library_id, &path).await?
        }
        M::CopyMediaToLibrary {
            target_library_id,
            source_path,
            file_name,
        } => {
            app.copy_media_to_library(&target_library_id, &source_path, &file_name)
                .await?
        }
        M::PairPeerDevice { peer_endpoint_id } => {
            app.pair_peer_device(peer_endpoint_id).await?
        }
        M::SetLocalAwareness {
            display_name,
            fingerprint,
            snapshot_id,
        } => {
            app.set_local_awareness(display_name, fingerprint, snapshot_id)
                .await
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn open_image(
    path: String,
    app: tauri::State<'_, AppState>,
) -> Result<LayerInfoResponse, String> {
    app.0.open_image(&path).await
}
#[tauri::command]
pub async fn open_image_encoded_bytes(
    bytes: Vec<u8>,
    file_name: Option<String>,
    app: tauri::State<'_, AppState>,
) -> Result<LayerInfoResponse, String> {
    app.0.open_image_encoded_bytes(bytes, file_name).await
}
/// Raw RGBA8 bytes decoded by the webview (already sRGB-encoded).
#[tauri::command]
pub async fn open_image_bytes(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    app: tauri::State<'_, AppState>,
) -> Result<LayerInfoResponse, String> {
    app.0.open_image_bytes(pixels, width, height).await
}
#[tauri::command]
pub async fn export_image(
    path: String,
    app: tauri::State<'_, AppState>,
) -> Result<(), String> {
    app.0.export_image(&path).await
}
#[tauri::command]
pub async fn get_peer_image_bytes(
    peer_endpoint_id: String,
    picture_id: String,
    app: tauri::State<'_, AppState>,
) -> Result<Vec<u8>, String> {
    app.0
        .get_peer_image_bytes(&peer_endpoint_id, &picture_id)
        .await
}
#[tauri::command]
pub async fn open_peer_image(
    peer_endpoint_id: String,
    picture_id: String,
    file_name: Option<String>,
    app: tauri::State<'_, AppState>,
) -> Result<LayerInfoResponse, String> {
    app.0
        .open_peer_image(&peer_endpoint_id, picture_id, file_name)
        .await
}
#[tauri::command]
pub async fn get_mask_thumbnail(
    params: GetMaskThumbnailParams,
    app: tauri::State<'_, AppState>,
) -> Result<MaskThumbnail, String> {
    app.0.editor().mask_thumbnail(params)
}
#[tauri::command]
pub async fn update_preview_viewports(
    generation: u64,
    quality: PreviewQuality,
    viewports: Vec<ArtboardViewport>,
    use_float16: Option<bool>,
    app: tauri::State<'_, AppState>,
) -> Result<(), String> {
    app.0.update_preview_viewports(
        generation,
        quality,
        viewports,
        if use_float16.unwrap_or(false) {
            PreviewFrameKind::RgbaFloat16
        } else {
            PreviewFrameKind::Rgba
        },
    )
}
