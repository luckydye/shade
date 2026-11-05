use crate::editor::{
    build_persisted_layer_stack, texture_id_for_fingerprint, ImageSources,
};
use crate::native::app::App;
use crate::native::events::{
    AppHost, PreviewColorSpace, PreviewFrame, PreviewFrameKind, PreviewQuality,
};
use serde::{Deserialize, Serialize};
use shade_lib::{FloatImage, LayerStack, PreviewCrop as GpuPreviewCrop, Renderer};
use std::sync::Arc;

pub enum RenderJob {
    /// Push-based preview render. Result is pushed to the preview channel
    /// instead of returned via oneshot. Carries `artboard_id` + `generation`
    /// so the frontend can discard stale frames.
    ViewportPreview {
        artboard_id: String,
        generation: u64,
        quality: PreviewQuality,
        stack: LayerStack,
        sources: Arc<std::collections::HashMap<shade_lib::TextureId, FloatImage>>,
        canvas_width: u32,
        canvas_height: u32,
        request: PreviewRenderRequest,
        use_float16: bool,
    },
    Export {
        stack: LayerStack,
        sources: Arc<std::collections::HashMap<shade_lib::TextureId, FloatImage>>,
        canvas_width: u32,
        canvas_height: u32,
        request: PreviewRenderRequest,
        response: tokio::sync::oneshot::Sender<Result<Vec<u8>, String>>,
    },
}
pub struct ThumbnailRenderJob {
    pub stack: LayerStack,
    pub sources: Arc<std::collections::HashMap<shade_lib::TextureId, FloatImage>>,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub request: PreviewRenderRequest,
    pub response: tokio::sync::oneshot::Sender<Result<Vec<u8>, String>>,
}
pub fn spawn_render_worker(
    host: Arc<dyn AppHost>,
) -> crossbeam_channel::Sender<RenderJob> {
    let (sender, receiver) = crossbeam_channel::unbounded::<RenderJob>();
    std::thread::Builder::new()
        .name("shade-render".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    log::error!("render worker: failed to create runtime: {e}");
                    return;
                }
            };
            let renderer = match runtime.block_on(Renderer::new()) {
                Ok(r) => r,
                Err(e) => {
                    log::error!("render worker: Renderer::new() failed: {e}");
                    return;
                }
            };
            let mut deferred: std::collections::VecDeque<RenderJob> =
                std::collections::VecDeque::new();
            loop {
                let mut job = match deferred.pop_front() {
                    Some(job) => job,
                    None => match receiver.recv() {
                        Ok(job) => job,
                        Err(_) => break,
                    },
                };
                if matches!(job, RenderJob::ViewportPreview { .. }) {
                    // Drain all currently-queued preview jobs (stopping at the
                    // first non-preview, which we defer). Then keep only the
                    // latest generation per artboard so a rapid burst of zoom
                    // updates skips straight to the latest viewport instead of
                    // rendering every intermediate frame.
                    let mut pending: Vec<RenderJob> = Vec::new();
                    pending.push(job);
                    loop {
                        match receiver.try_recv() {
                            Ok(next_job) => match &next_job {
                                RenderJob::ViewportPreview { .. } => {
                                    pending.push(next_job);
                                }
                                _ => {
                                    deferred.push_back(next_job);
                                    break;
                                }
                            },
                            Err(crossbeam_channel::TryRecvError::Empty) => break,
                            Err(crossbeam_channel::TryRecvError::Disconnected) => break,
                        }
                    }
                    use std::collections::HashMap;
                    let mut latest: HashMap<String, RenderJob> = HashMap::new();
                    for p in pending {
                        if let RenderJob::ViewportPreview {
                            ref artboard_id,
                            generation,
                            ..
                        } = p
                        {
                            let aid = artboard_id.clone();
                            let keep = match latest.get(&aid) {
                                Some(RenderJob::ViewportPreview {
                                    generation: existing_gen,
                                    ..
                                }) => generation >= *existing_gen,
                                _ => true,
                            };
                            if keep {
                                latest.insert(aid, p);
                            }
                        }
                    }
                    let mut kept: Vec<RenderJob> = latest.into_values().collect();
                    job = match kept.pop() {
                        Some(j) => j,
                        None => continue,
                    };
                    // Stash the rest to be processed next loop iterations.
                    // Front of `deferred` may hold a non-preview we just saw;
                    // push the remaining previews behind it so it still wins.
                    for remaining in kept {
                        deferred.push_back(remaining);
                    }
                }
                match job {
                    RenderJob::ViewportPreview {
                        artboard_id,
                        generation,
                        quality,
                        stack,
                        sources,
                        canvas_width,
                        canvas_height,
                        request,
                        use_float16,
                    } => {
                        let crop = request.crop.clone().map(|c| GpuPreviewCrop {
                            x: c.x,
                            y: c.y,
                            width: c.width,
                            height: c.height,
                        });
                        let crop_rect = request.crop.clone();
                        let target_w = request.target_width;
                        let target_h = request.target_height;
                        let frame_result = if use_float16 {
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                runtime
                                    .block_on(renderer.render_stack_preview_f16(
                                        &stack,
                                        sources.as_ref(),
                                        canvas_width,
                                        canvas_height,
                                        target_w,
                                        target_h,
                                        crop,
                                    ))
                                    .map(|pixels: Vec<u16>| {
                                        let mut bytes =
                                            Vec::with_capacity(pixels.len() * 2);
                                        for word in pixels {
                                            bytes.extend_from_slice(&word.to_le_bytes());
                                        }
                                        bytes
                                    })
                                    .map_err(|e| e.to_string())
                            }))
                            .unwrap_or_else(|e| {
                                Err(shade_io::image_loader::panic_payload_message(e))
                            })
                        } else {
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                runtime
                                    .block_on(renderer.render_stack_preview(
                                        &stack,
                                        sources.as_ref(),
                                        canvas_width,
                                        canvas_height,
                                        target_w,
                                        target_h,
                                        crop,
                                    ))
                                    .map_err(|e| e.to_string())
                            }))
                            .unwrap_or_else(|e| {
                                Err(shade_io::image_loader::panic_payload_message(e))
                            })
                        };
                        match frame_result {
                            Ok(pixels) => {
                                let (crop_x, crop_y, crop_w, crop_h) = crop_rect
                                    .as_ref()
                                    .map(|c| {
                                        (
                                            c.x as f64,
                                            c.y as f64,
                                            c.width as f64,
                                            c.height as f64,
                                        )
                                    })
                                    .unwrap_or((
                                        0.0,
                                        0.0,
                                        canvas_width as f64,
                                        canvas_height as f64,
                                    ));
                                let frame = PreviewFrame {
                                    artboard_id,
                                    generation,
                                    quality,
                                    width: target_w,
                                    height: target_h,
                                    crop_x,
                                    crop_y,
                                    crop_width: crop_w,
                                    crop_height: crop_h,
                                    kind: if use_float16 {
                                        PreviewFrameKind::RgbaFloat16
                                    } else {
                                        PreviewFrameKind::Rgba
                                    },
                                    color_space: if use_float16 {
                                        PreviewColorSpace::DisplayP3
                                    } else {
                                        PreviewColorSpace::Srgb
                                    },
                                    pixels,
                                };
                                host.preview_frame(frame);
                            }
                            Err(error) => {
                                log::error!("viewport preview render failed: {error}");
                            }
                        }
                    }
                    RenderJob::Export {
                        stack,
                        sources,
                        canvas_width,
                        canvas_height,
                        request,
                        response,
                    } => {
                        let result = std::panic::catch_unwind(
                            std::panic::AssertUnwindSafe(|| {
                                runtime
                                    .block_on(renderer.render_stack_preview(
                                        &stack,
                                        sources.as_ref(),
                                        canvas_width,
                                        canvas_height,
                                        request.target_width,
                                        request.target_height,
                                        request.crop.map(|crop| GpuPreviewCrop {
                                            x: crop.x,
                                            y: crop.y,
                                            width: crop.width,
                                            height: crop.height,
                                        }),
                                    ))
                                    .map_err(|e| e.to_string())
                            }),
                        )
                        .unwrap_or_else(|e| {
                            Err(shade_io::image_loader::panic_payload_message(e))
                        });
                        let _ = response.send(result);
                    }
                }
            }
        })
        .expect("failed to spawn render worker thread");
    sender
}
pub fn spawn_thumbnail_render_worker() -> crossbeam_channel::Sender<ThumbnailRenderJob> {
    let (sender, receiver) = crossbeam_channel::unbounded::<ThumbnailRenderJob>();
    std::thread::Builder::new()
        .name("shade-thumbnail-render".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("failed to create thumbnail render runtime");
            let renderer = runtime.block_on(Renderer::new()).map_err(|e| e.to_string());
            while let Ok(job) = receiver.recv() {
                let result = match &renderer {
                    Ok(renderer) => {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            runtime
                                .block_on(renderer.render_stack_preview(
                                    &job.stack,
                                    job.sources.as_ref(),
                                    job.canvas_width,
                                    job.canvas_height,
                                    job.request.target_width,
                                    job.request.target_height,
                                    job.request.crop.map(|crop| GpuPreviewCrop {
                                        x: crop.x,
                                        y: crop.y,
                                        width: crop.width,
                                        height: crop.height,
                                    }),
                                ))
                                .map_err(|e| e.to_string())
                                .and_then(|pixels| {
                                    encode_jpeg_thumbnail(
                                        pixels,
                                        job.request.target_width,
                                        job.request.target_height,
                                    )
                                })
                        }))
                        .unwrap_or_else(|e| {
                            Err(shade_io::image_loader::panic_payload_message(e))
                        })
                    }
                    Err(error) => Err(error.clone()),
                };
                let _ = job.response.send(result);
                if let Ok(renderer) = &renderer {
                    renderer.clear_image_cache();
                }
            }
        })
        .expect("failed to spawn thumbnail render worker thread");
    sender
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct PreviewCrop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct PreviewRenderRequest {
    pub target_width: u32,
    pub target_height: u32,
    pub crop: Option<PreviewCrop>,
    pub ignore_frame: Option<bool>,
}
pub fn export_dimension(value: f32, axis: &str) -> Result<u32, String> {
    if !value.is_finite() {
        return Err(format!("crop {axis} must be finite"));
    }
    let rounded = value.round();
    if rounded < 1.0 || rounded > u32::MAX as f32 {
        return Err(format!("crop {axis} is out of range"));
    }
    Ok(rounded as u32)
}
pub fn export_render_request(
    stack: &LayerStack,
    canvas_width: u32,
    canvas_height: u32,
) -> Result<PreviewRenderRequest, String> {
    let crop = stack.frame.map(|frame| PreviewCrop {
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
    });
    let target_width = match &crop {
        Some(crop) => export_dimension(crop.width, "width")?,
        None => canvas_width,
    };
    let target_height = match &crop {
        Some(crop) => export_dimension(crop.height, "height")?,
        None => canvas_height,
    };
    Ok(PreviewRenderRequest {
        target_width,
        target_height,
        crop,
        ignore_frame: None,
    })
}
pub fn thumbnail_render_request(
    stack: &LayerStack,
    canvas_width: u32,
    canvas_height: u32,
) -> Result<PreviewRenderRequest, String> {
    let request = export_render_request(stack, canvas_width, canvas_height)?;
    let longest_edge = request.target_width.max(request.target_height);
    if longest_edge <= 320 {
        return Ok(request);
    }
    Ok(PreviewRenderRequest {
        target_width: std::cmp::max(
            1,
            ((request.target_width as f64 * 320.0) / longest_edge as f64).round() as u32,
        ),
        target_height: std::cmp::max(
            1,
            ((request.target_height as f64 * 320.0) / longest_edge as f64).round() as u32,
        ),
        crop: request.crop,
        ignore_frame: request.ignore_frame,
    })
}
pub fn encode_jpeg_thumbnail(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or("failed to wrap rendered thumbnail pixels")?;
    let mut jpeg = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .map_err(|error| error.to_string())?;
    Ok(jpeg)
}
impl App {
    /// Render the persisted edits of `picture_id` as a JPEG thumbnail, or
    /// `None` when it has no snapshot. Returns `(jpeg, fingerprint)`.
    pub async fn render_snapshot_thumbnail_bytes(
        &self,
        picture_id: &str,
    ) -> Result<Option<(Vec<u8>, String)>, String> {
        if !self.has_snapshot_for_source(picture_id).await? {
            return Ok(None);
        }
        let _permit = self
            .thumbnail_decode_semaphore
            .acquire()
            .await
            .map_err(|e| e.to_string())?;
        let opened = self.open_source_image(picture_id, false).await?;
        let Some(persisted) = self
            .load_latest_edit_version_for(&opened.fingerprint, Some(picture_id))
            .await?
        else {
            return Ok(None);
        };
        let texture_id = texture_id_for_fingerprint(&opened.fingerprint)?;
        let canvas_width = opened.image.width;
        let canvas_height = opened.image.height;
        let stack = build_persisted_layer_stack(
            texture_id,
            canvas_width,
            canvas_height,
            &persisted,
        )?;
        let request = thumbnail_render_request(&stack, canvas_width, canvas_height)?;
        let sources = Arc::new(std::collections::HashMap::from([(
            texture_id,
            opened.image,
        )]));
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        self.thumbnail_render_sender
            .send(ThumbnailRenderJob {
                stack,
                sources,
                canvas_width,
                canvas_height,
                request,
                response: response_tx,
            })
            .map_err(|e| e.to_string())?;
        let bytes = response_rx.await.map_err(|error| error.to_string())??;
        Ok(Some((bytes, opened.fingerprint)))
    }

    /// Render `stack` at export resolution on the render worker; RGBA8.
    pub async fn render_export(
        &self,
        stack: LayerStack,
        sources: ImageSources,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<(Vec<u8>, u32, u32), String> {
        let request = export_render_request(&stack, canvas_width, canvas_height)?;
        let (width, height) = (request.target_width, request.target_height);
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        self.render_sender
            .send(RenderJob::Export {
                stack,
                sources,
                canvas_width,
                canvas_height,
                request,
                response: response_tx,
            })
            .map_err(|e| e.to_string())?;
        let pixels = response_rx.await.map_err(|e| e.to_string())??;
        Ok((pixels, width, height))
    }
}
