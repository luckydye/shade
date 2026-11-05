use crate::editor::{
    build_persisted_layer_stack, texture_id_for_fingerprint, ImageSources,
};
use crate::native::app::App;
use crate::native::events::{
    AppHost, PreviewColorSpace, PreviewFrame, PreviewFrameKind, PreviewQuality,
};
use serde::{Deserialize, Serialize};
use shade_lib::{
    ColorSpace, FloatImage, LayerStack, PreviewCrop as GpuPreviewCrop, PreviewViewport,
    Renderer,
};
use std::collections::HashMap;
use std::sync::Arc;

pub enum RenderJob {
    /// Push-based preview render, delivered through `AppHost::preview_frame`.
    /// Carries `artboard_id` + `generation` so the host can discard stale frames.
    ViewportPreview {
        artboard_id: String,
        generation: u64,
        quality: PreviewQuality,
        stack: LayerStack,
        sources: ImageSources,
        canvas_width: u32,
        canvas_height: u32,
        request: PreviewRenderRequest,
        kind: PreviewFrameKind,
    },
    Export {
        stack: LayerStack,
        sources: ImageSources,
        canvas_width: u32,
        canvas_height: u32,
        request: PreviewRenderRequest,
        response: tokio::sync::oneshot::Sender<Result<Vec<u8>, String>>,
    },
}
pub struct ThumbnailRenderJob {
    pub stack: LayerStack,
    pub sources: ImageSources,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub request: PreviewRenderRequest,
    pub response: tokio::sync::oneshot::Sender<Result<Vec<u8>, String>>,
}

/// Sources uploaded for `Renderer::render_preview`, keyed by texture id with
/// the pixel buffer they were uploaded from.
pub type ResidentSources = HashMap<shade_lib::TextureId, Arc<[f32]>>;

/// Make the renderer's resident preview sources match `sources`: upload new or
/// replaced images, evict ones no longer referenced.
pub fn sync_resident_sources(
    renderer: &Renderer,
    resident: &mut ResidentSources,
    sources: &HashMap<shade_lib::TextureId, FloatImage>,
) {
    resident.retain(|id, pixels| {
        let keep = sources
            .get(id)
            .is_some_and(|image| Arc::ptr_eq(&image.pixels, pixels));
        if !keep {
            renderer.remove_preview_source(*id);
        }
        keep
    });
    for (id, image) in sources {
        if !resident.contains_key(id) {
            renderer.set_preview_source(*id, image);
            resident.insert(*id, image.pixels.clone());
        }
    }
}

pub fn gpu_crop(crop: &PreviewCrop) -> GpuPreviewCrop {
    GpuPreviewCrop {
        x: crop.x,
        y: crop.y,
        width: crop.width,
        height: crop.height,
    }
}

/// Render one viewport preview to `kind`-encoded pixels.
#[allow(clippy::too_many_arguments)]
pub fn render_viewport_pixels(
    runtime: &tokio::runtime::Runtime,
    renderer: &Renderer,
    resident: &mut ResidentSources,
    stack: &LayerStack,
    sources: &HashMap<shade_lib::TextureId, FloatImage>,
    canvas_width: u32,
    canvas_height: u32,
    quality: PreviewQuality,
    request: &PreviewRenderRequest,
    kind: PreviewFrameKind,
) -> Result<(Vec<u8>, Option<crate::preview::PreviewDirtyRect>), String> {
    let crop = gpu_crop(
        request
            .crop
            .as_ref()
            .expect("viewport preview jobs always carry a crop"),
    );
    let (width, height) = (request.target_width, request.target_height);
    assert!(
        request.dirty.is_none() || matches!(kind, PreviewFrameKind::Bgra8),
        "dirty preview regions need BGRA8 frames"
    );
    match kind {
        PreviewFrameKind::Rgba => runtime
            .block_on(renderer.render_stack_preview(
                stack,
                sources,
                canvas_width,
                canvas_height,
                width,
                height,
                Some(crop),
            ))
            .map(|pixels| (pixels, None))
            .map_err(|e| e.to_string()),
        PreviewFrameKind::RgbaFloat16 => runtime
            .block_on(renderer.render_stack_preview_f16(
                stack,
                sources,
                canvas_width,
                canvas_height,
                width,
                height,
                Some(crop),
            ))
            .map(|words| (words.into_iter().flat_map(u16::to_le_bytes).collect(), None))
            .map_err(|e| e.to_string()),
        PreviewFrameKind::Bgra8 => {
            sync_resident_sources(renderer, resident, sources);
            let quality = match quality {
                PreviewQuality::Interactive => shade_lib::PreviewQuality::Interactive,
                PreviewQuality::Final => shade_lib::PreviewQuality::Final,
            };
            runtime
                .block_on(renderer.render_preview(
                    stack,
                    canvas_width,
                    canvas_height,
                    &PreviewViewport {
                        region: crop,
                        width,
                        height,
                    },
                    &ColorSpace::Srgb,
                    quality,
                    request.dirty.map(|dirty| shade_lib::PixelRect {
                        x: dirty.x,
                        y: dirty.y,
                        width: dirty.width,
                        height: dirty.height,
                    }),
                ))
                .map(|pixels| {
                    let rect = pixels.rect;
                    let full = rect.width == width && rect.height == height;
                    let dirty = (!full).then_some(crate::preview::PreviewDirtyRect {
                        x: rect.x,
                        y: rect.y,
                        width: rect.width,
                        height: rect.height,
                    });
                    (pixels.bgra, dirty)
                })
                .map_err(|e| e.to_string())
        }
    }
}

/// Keep only the newest preview job per artboard (jobs arrive in generation
/// order), so a burst of viewport updates renders just the latest state.
pub fn latest_preview_jobs(jobs: Vec<RenderJob>) -> Vec<RenderJob> {
    let mut latest: Vec<RenderJob> = Vec::new();
    for job in jobs {
        let RenderJob::ViewportPreview { artboard_id, .. } = &job else {
            unreachable!("only preview jobs are coalesced");
        };
        let existing = latest.iter().position(|kept| {
            matches!(kept, RenderJob::ViewportPreview { artboard_id: kept_id, .. } if kept_id == artboard_id)
        });
        match existing {
            Some(index) => {
                let superseded = std::mem::replace(&mut latest[index], job);
                merge_superseded_dirty(&superseded, &mut latest[index]);
            }
            None => latest.push(job),
        }
    }
    latest
}

/// A coalesced-away preview never reaches the host, so the job replacing it
/// must also cover what it changed: the union of both dirty regions when
/// both target the same viewport, the whole frame otherwise.
pub fn merge_superseded_dirty(superseded: &RenderJob, job: &mut RenderJob) {
    let (
        RenderJob::ViewportPreview { request: old, .. },
        RenderJob::ViewportPreview { request: new, .. },
    ) = (superseded, job)
    else {
        unreachable!("only preview jobs are coalesced");
    };
    let same_viewport = old.target_width == new.target_width
        && old.target_height == new.target_height
        && old.crop == new.crop;
    new.dirty = match (old.dirty, new.dirty) {
        (Some(a), Some(b)) if same_viewport => Some(a.union(b)),
        _ => None,
    };
}

pub fn spawn_render_worker(
    host: Arc<dyn AppHost>,
) -> crossbeam_channel::Sender<RenderJob> {
    let (sender, receiver) = crossbeam_channel::unbounded::<RenderJob>();
    std::thread::Builder::new()
        .name("shade-render".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("render worker: failed to create runtime");
            let renderer = runtime
                .block_on(Renderer::new())
                .expect("render worker: Renderer::new() failed");
            let mut resident = ResidentSources::new();
            let mut deferred = std::collections::VecDeque::<RenderJob>::new();
            loop {
                let job = match deferred.pop_front() {
                    Some(job) => job,
                    None => match receiver.recv() {
                        Ok(job) => job,
                        Err(_) => break,
                    },
                };
                let job = if matches!(job, RenderJob::ViewportPreview { .. }) {
                    // Drain the queued preview jobs (a non-preview stops the
                    // drain and stays ahead of them), keep the newest per artboard.
                    let mut pending = vec![job];
                    let mut barrier = None;
                    while let Ok(next) = receiver.try_recv() {
                        if matches!(next, RenderJob::ViewportPreview { .. }) {
                            pending.push(next);
                        } else {
                            barrier = Some(next);
                            break;
                        }
                    }
                    let mut latest = latest_preview_jobs(pending).into_iter();
                    let job = latest.next().expect("at least one preview job");
                    deferred.extend(barrier);
                    deferred.extend(latest);
                    job
                } else {
                    job
                };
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
                        kind,
                    } => {
                        let result =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                render_viewport_pixels(
                                    &runtime,
                                    &renderer,
                                    &mut resident,
                                    &stack,
                                    sources.as_ref(),
                                    canvas_width,
                                    canvas_height,
                                    quality,
                                    &request,
                                    kind,
                                )
                            }))
                            .unwrap_or_else(|e| {
                                Err(shade_io::image_loader::panic_payload_message(e))
                            });
                        let (pixels, dirty) = match result {
                            Ok(rendered) => rendered,
                            Err(error) => {
                                log::error!("viewport preview render failed: {error}");
                                continue;
                            }
                        };
                        let crop = request.crop.expect("checked while rendering");
                        host.preview_frame(PreviewFrame {
                            artboard_id,
                            generation,
                            quality,
                            width: request.target_width,
                            height: request.target_height,
                            crop_x: crop.x as f64,
                            crop_y: crop.y as f64,
                            crop_width: crop.width as f64,
                            crop_height: crop.height as f64,
                            kind,
                            color_space: match kind {
                                PreviewFrameKind::RgbaFloat16 => PreviewColorSpace::DisplayP3,
                                PreviewFrameKind::Rgba | PreviewFrameKind::Bgra8 => {
                                    PreviewColorSpace::Srgb
                                }
                            },
                            pixels,
                            dirty,
                        });
                    }
                    RenderJob::Export {
                        stack,
                        sources,
                        canvas_width,
                        canvas_height,
                        request,
                        response,
                    } => {
                        let result =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                runtime
                                    .block_on(renderer.render_stack_preview(
                                        &stack,
                                        sources.as_ref(),
                                        canvas_width,
                                        canvas_height,
                                        request.target_width,
                                        request.target_height,
                                        request.crop.as_ref().map(gpu_crop),
                                    ))
                                    .map_err(|e| e.to_string())
                            }))
                            .unwrap_or_else(|e| {
                                Err(shade_io::image_loader::panic_payload_message(e))
                            });
                        // The requester may have gone away; nobody to deliver to.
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
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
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
    /// Viewport previews only: see [`crate::preview::ArtboardViewport::dirty`].
    pub dirty: Option<crate::preview::PreviewDirtyRect>,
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
        dirty: None,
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
        dirty: None,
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
