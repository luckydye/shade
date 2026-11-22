use anyhow::Result;
use futures_channel::oneshot;
use half::f16;
use shade_lib::{
    compute_text_aabb, outline_glyph, AdjustmentOp, AffineTransform, ColorMatrix3x3,
    ColorSpace, FloatImage, GlyphBufferLayout, HslParams, Layer, LayerStack, PlacedGlyph,
    TextContent, TextLayoutEngine, TextStyle, TextureId, ToneParams,
    DEFAULT_BANDS_PER_AXIS,
};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use wgpu::{
    BufferDescriptor, BufferUsages, Extent3d, ImageCopyBuffer, ImageCopyTexture,
    ImageDataLayout, MapMode, Origin3d, TextureAspect, TextureDescriptor,
    TextureDimension, TextureUsages,
};

use crate::{
    color::{linear_to_acescct_channel, srgb_to_linear},
    color_transform::{ColorTransformPipeline, ColorTransformUniform},
    composite::{
        create_rw_mask_texture, upload_mask_texture, BrushStampPipeline,
        BrushStampUniform, CompositePipeline, CompositeUniform,
    },
    denoise::DenoisePipeline,
    pipelines::{
        ColorPipeline, CropPipeline, CropUniform, CurvesPipeline, EffectSpace,
        GlowPipeline, GrainPipeline, HslPipeline, LsCurvePipeline, SharpenPipeline,
        VignettePipeline,
    },
    preview::{
        PixelRect, PreviewEncodePipeline, PreviewPixels, PreviewQuality, PreviewReadback,
        PreviewViewport,
    },
    sharpen2::SharpenTwoPassPipeline,
    text_pipeline::TextPipeline,
    texture_cache::{TextureCache, TextureCacheKey},
    GpuContext, TonePipeline, INTERNAL_TEXTURE_FORMAT,
};

const PREVIEW_SRGB_LUT_SIZE: usize = 8192;
const READBACK_BUFFER_POOL_BUDGET_BYTES: u64 = 256 * 1024 * 1024;

pub struct ReadbackBufferPool {
    pub buffers: HashMap<u64, Vec<wgpu::Buffer>>,
    pub lru: VecDeque<u64>,
    pub bytes: u64,
}

impl ReadbackBufferPool {
    pub fn new() -> Self {
        Self {
            buffers: HashMap::new(),
            lru: VecDeque::new(),
            bytes: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RendererMemoryStats {
    pub work_texture_pool_bytes: u64,
    pub work_texture_pool_textures: usize,
    pub texture_cache_bytes: u64,
    pub texture_cache_textures: usize,
    pub readback_buffer_pool_bytes: u64,
    pub readback_buffer_pool_buffers: usize,
}

#[derive(Clone, Debug)]
pub struct PreviewCrop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// High-level renderer: owns the GPU context and all compute pipelines.
pub struct Renderer {
    pub ctx: GpuContext,
    pub tone_pipeline: TonePipeline,
    pub curves_pipeline: CurvesPipeline,
    pub ls_curve_pipeline: LsCurvePipeline,
    pub color_pipeline: ColorPipeline,
    pub vignette_pipeline: VignettePipeline,
    pub sharpen_pipeline: SharpenPipeline,
    pub grain_pipeline: GrainPipeline,
    pub glow_pipeline: GlowPipeline,
    pub hsl_pipeline: HslPipeline,
    pub crop_pipeline: CropPipeline,
    pub composite_pipeline: CompositePipeline,
    pub brush_stamp_pipeline: Option<BrushStampPipeline>,
    pub sharpen2_pipeline: SharpenTwoPassPipeline,
    pub denoise_pipeline: Option<DenoisePipeline>,
    pub texture_cache: TextureCache,
    pub color_transform_pipeline: ColorTransformPipeline,
    pub text_pipeline: TextPipeline,
    pub preview_encode_pipeline: PreviewEncodePipeline,
    /// GPU-resident source textures for `render_preview`, keyed by layer texture id.
    pub preview_sources: RefCell<HashMap<TextureId, Arc<wgpu::Texture>>>,
    pub preview_readback: RefCell<Option<PreviewReadback>>,
    /// GPU mask textures keyed by mask id, with the pixel buffer each was
    /// uploaded from. Holding the `Arc` makes every later `Arc::make_mut` on
    /// those pixels (brush stamps) reallocate, so pointer identity is a
    /// reliable version check.
    pub mask_textures: RefCell<HashMap<shade_lib::MaskId, (Arc<[u8]>, Arc<wgpu::Texture>)>>,
    /// A group member's mask multiplied with its group's mask, by (member,
    /// group) mask id, with the pixels it was built from.
    pub combined_mask_textures: RefCell<
        HashMap<
            (shade_lib::MaskId, shade_lib::MaskId, bool, bool),
            (Arc<[u8]>, Arc<[u8]>, Arc<wgpu::Texture>),
        >,
    >,
    readback_buffer_pool: Mutex<ReadbackBufferPool>,
}

impl Renderer {
    /// Create a new headless renderer, initialising the GPU context and compiling all shaders.
    pub async fn new() -> Result<Self> {
        let ctx = GpuContext::new_headless().await?;
        let tone_pipeline = TonePipeline::new(&ctx)?;
        let curves_pipeline = CurvesPipeline::new(&ctx)?;
        let ls_curve_pipeline = LsCurvePipeline::new(&ctx)?;
        let color_pipeline = ColorPipeline::new(&ctx)?;
        let vignette_pipeline = VignettePipeline::new(&ctx)?;
        let sharpen_pipeline = SharpenPipeline::new(&ctx)?;
        let grain_pipeline = GrainPipeline::new(&ctx)?;
        let glow_pipeline = GlowPipeline::new(&ctx)?;
        let hsl_pipeline = HslPipeline::new(&ctx)?;
        let crop_pipeline = CropPipeline::new(&ctx)?;
        let composite_pipeline = CompositePipeline::new(&ctx)?;
        let brush_stamp_pipeline = if ctx
            .device
            .features()
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
        {
            Some(BrushStampPipeline::new(&ctx)?)
        } else {
            None
        };
        let sharpen2_pipeline = SharpenTwoPassPipeline::new(&ctx);
        let denoise_pipeline = DenoisePipeline::new(&ctx);
        let texture_cache = TextureCache::new();
        let color_transform_pipeline = ColorTransformPipeline::new(&ctx);
        let text_pipeline = TextPipeline::new(&ctx)?;
        let preview_encode_pipeline = PreviewEncodePipeline::new(&ctx);
        Ok(Self {
            ctx,
            tone_pipeline,
            curves_pipeline,
            ls_curve_pipeline,
            color_pipeline,
            vignette_pipeline,
            sharpen_pipeline,
            grain_pipeline,
            glow_pipeline,
            hsl_pipeline,
            crop_pipeline,
            composite_pipeline,
            brush_stamp_pipeline,
            sharpen2_pipeline,
            denoise_pipeline,
            texture_cache,
            color_transform_pipeline,
            text_pipeline,
            preview_encode_pipeline,
            preview_sources: RefCell::new(HashMap::new()),
            preview_readback: RefCell::new(None),
            mask_textures: RefCell::new(HashMap::new()),
            combined_mask_textures: RefCell::new(HashMap::new()),
            readback_buffer_pool: Mutex::new(ReadbackBufferPool::new()),
        })
    }

    pub fn clear_image_cache(&self) {
        self.texture_cache.clear();
    }

    pub fn trim_memory(&self) {
        self.texture_cache.clear();
        self.preview_readback.replace(None);
        self.ctx.clear_work_texture_pool();
        self.clear_readback_buffer_pool();
    }

    pub fn memory_stats(&self) -> RendererMemoryStats {
        let work_pool = self
            .ctx
            .work_texture_pool
            .lock()
            .expect("work texture pool poisoned");
        let texture_cache = self.texture_cache.state.borrow();
        let readback_pool = self
            .readback_buffer_pool
            .lock()
            .expect("readback buffer pool poisoned");
        RendererMemoryStats {
            work_texture_pool_bytes: work_pool.bytes,
            work_texture_pool_textures: work_pool.textures.values().map(Vec::len).sum(),
            texture_cache_bytes: texture_cache.bytes,
            texture_cache_textures: texture_cache.map.len(),
            readback_buffer_pool_bytes: readback_pool.bytes,
            readback_buffer_pool_buffers: readback_pool
                .buffers
                .values()
                .map(Vec::len)
                .sum(),
        }
    }

    pub async fn render_with_ops_f32(
        &self,
        input_data: &[f32],
        width: u32,
        height: u32,
        ops: &[AdjustmentOp],
    ) -> Result<Vec<f32>> {
        let input_tex =
            self.upload_float_texture(input_data, width, height, "input texture");
        let final_tex = self.render_texture_with_ops(
            &input_tex,
            ops,
            (0.0, 0.0),
            (1.0, 1.0),
            full_texture_effect_space(&input_tex),
            None,
        )?;
        let result = self
            .readback_work_texture_to_f32(&final_tex, width, height)
            .await;
        self.ctx.release_work_texture(final_tex);
        result
    }

    /// Process a single video frame through the adjustment pipeline.
    ///
    /// `frame_index` is used to seed per-frame grain variation so that film grain
    /// is temporally animated rather than frozen across all frames.
    /// Returns RGBA8 (u8) pixels ready for a video encoder.
    pub async fn render_frame(
        &self,
        input_data: &[f32],
        width: u32,
        height: u32,
        ops: &[AdjustmentOp],
        frame_index: u64,
    ) -> Result<Vec<u8>> {
        let input_tex =
            self.upload_float_texture(input_data, width, height, "frame input");
        let final_tex = self.render_texture_with_ops(
            &input_tex,
            ops,
            (0.0, 0.0),
            (1.0, 1.0),
            full_texture_effect_space(&input_tex),
            Some(frame_index),
        )?;
        let result = self
            .readback_work_texture_to_u8(&final_tex, width, height)
            .await;
        self.ctx.release_work_texture(final_tex);
        result
    }

    fn render_texture_with_ops(
        &self,
        input_tex: &wgpu::Texture,
        ops: &[AdjustmentOp],
        // Full-image UV offset/scale for vignette (use (0,0)/(1,1) when no crop).
        vignette_uv_offset: (f32, f32),
        vignette_uv_scale: (f32, f32),
        effect_space: EffectSpace,
        // Video frame index for temporal grain variation. None for single-image rendering.
        frame_index: Option<u64>,
    ) -> Result<wgpu::Texture> {
        let mut current_tex: &wgpu::Texture = input_tex;
        let mut owned_textures: Vec<wgpu::Texture> = Vec::new();
        for op in ops {
            let output = match op {
                AdjustmentOp::Tone {
                    exposure,
                    contrast,
                    blacks,
                    whites,
                    highlights,
                    shadows,
                    gamma,
                } => self.tone_pipeline.process(
                    &self.ctx,
                    current_tex,
                    ToneParams {
                        exposure: *exposure,
                        contrast: *contrast,
                        blacks: *blacks,
                        whites: *whites,
                        highlights: *highlights,
                        shadows: *shadows,
                        gamma: *gamma,
                        _pad: 0.0,
                    },
                )?,
                AdjustmentOp::Curves {
                    lut_r,
                    lut_g,
                    lut_b,
                    lut_master,
                    per_channel,
                    control_points: _,
                } => self.curves_pipeline.process(
                    &self.ctx,
                    current_tex,
                    lut_r,
                    lut_g,
                    lut_b,
                    lut_master,
                    *per_channel,
                )?,
                AdjustmentOp::LsCurve {
                    lut,
                    control_points: _,
                } => self
                    .ls_curve_pipeline
                    .process(&self.ctx, current_tex, lut)?,
                AdjustmentOp::Color(params) => {
                    self.color_pipeline
                        .process(&self.ctx, current_tex, *params)?
                }
                AdjustmentOp::Vignette(params) => self.vignette_pipeline.process(
                    &self.ctx,
                    current_tex,
                    *params,
                    vignette_uv_offset,
                    vignette_uv_scale,
                )?,
                AdjustmentOp::Sharpen(params) => self.sharpen2_pipeline.process(
                    &self.ctx,
                    current_tex,
                    *params,
                    effect_space,
                ),
                AdjustmentOp::Grain(params) => {
                    let mut grain = *params;
                    // Modulate seed per-frame so grain varies temporally in video.
                    // Without this every frame would share identical noise (frozen grain).
                    if let Some(fi) = frame_index {
                        grain.seed += fi as f32 * 0.12345678;
                    }
                    self.grain_pipeline.process(
                        &self.ctx,
                        current_tex,
                        grain,
                        effect_space,
                    )?
                }
                AdjustmentOp::Glow(params) => self.glow_pipeline.process(
                    &self.ctx,
                    current_tex,
                    *params,
                    effect_space,
                )?,
                AdjustmentOp::Hsl(params) => {
                    self.hsl_pipeline.process(&self.ctx, current_tex, *params)?
                }
                AdjustmentOp::Denoise(params) => {
                    if let Some(pipeline) = &self.denoise_pipeline {
                        pipeline.process(&self.ctx, current_tex, *params, effect_space)
                    } else {
                        let (w, h) = (current_tex.width(), current_tex.height());
                        let output =
                            self.ctx.acquire_work_texture(w, h, "denoise_passthrough");
                        let mut encoder = self.ctx.device.create_command_encoder(
                            &wgpu::CommandEncoderDescriptor {
                                label: Some("denoise_passthrough"),
                            },
                        );
                        encoder.copy_texture_to_texture(
                            current_tex.as_image_copy(),
                            output.as_image_copy(),
                            wgpu::Extent3d {
                                width: w,
                                height: h,
                                depth_or_array_layers: 1,
                            },
                        );
                        self.ctx.queue.submit(std::iter::once(encoder.finish()));
                        output
                    }
                }
            };
            if let Some(previous_output) = owned_textures.pop() {
                self.ctx.release_work_texture(previous_output);
            }
            owned_textures.push(output);
            current_tex = owned_textures.last().unwrap();
        }
        if let Some(texture) = owned_textures.pop() {
            Ok(texture)
        } else {
            self.tone_pipeline
                .process(&self.ctx, input_tex, ToneParams::default())
        }
    }

    /// Render a full `LayerStack` to a flat RGBA8 image.
    ///
    /// `image_sources`: map from TextureId → (pixels: Vec<u8>, width, height)
    pub async fn render_stack(
        &self,
        stack: &LayerStack,
        image_sources: &HashMap<TextureId, FloatImage>,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<Vec<u8>> {
        self.render_stack_preview(
            stack,
            image_sources,
            canvas_width,
            canvas_height,
            canvas_width,
            canvas_height,
            None,
        )
        .await
    }

    pub async fn render_stack_preview(
        &self,
        stack: &LayerStack,
        image_sources: &HashMap<TextureId, FloatImage>,
        canvas_width: u32,
        canvas_height: u32,
        target_width: u32,
        target_height: u32,
        crop: Option<PreviewCrop>,
    ) -> Result<Vec<u8>> {
        let final_accum = self.render_stack_preview_texture(
            stack,
            image_sources,
            canvas_width,
            canvas_height,
            target_width,
            target_height,
            crop,
        )?;
        let result = self
            .readback_work_texture_to_preview_u8(
                &final_accum,
                target_width,
                target_height,
            )
            .await;
        self.ctx.release_work_texture(final_accum);
        result
    }

    /// Render `stack` from GPU-resident sources ([`Self::set_preview_source`]) to
    /// premultiplied RGBA half floats (`f16` bits) in linear light, unclamped.
    /// `crop` is the region of the document frame to render (`None`: all of it);
    /// `primaries` takes linear AP1 to the output primaries, e.g.
    /// [`ColorMatrix3x3::AP1_TO_DISPLAY_P3`].
    pub async fn render_stack_linear_f16(
        &self,
        stack: &LayerStack,
        canvas_width: u32,
        canvas_height: u32,
        target_width: u32,
        target_height: u32,
        crop: Option<PreviewCrop>,
        quality: PreviewQuality,
        primaries: &ColorMatrix3x3,
    ) -> Result<Vec<u16>> {
        for (_, entry) in stack.layers.iter().enumerate().filter(|(i, _)| stack.renders(*i)) {
            if let Layer::Image { texture_id, .. } = &entry.layer {
                if !self.preview_sources.borrow().contains_key(texture_id) {
                    anyhow::bail!("preview source {texture_id} was not uploaded");
                }
            }
        }
        let accum = self.render_stack_texture(
            stack,
            &|id| self.preview_sources.borrow().get(&id).cloned(),
            canvas_width,
            canvas_height,
            target_width,
            target_height,
            crop,
            quality,
        )?;
        let linear = self.apply_color_transform(
            &accum,
            ColorTransformUniform::acescct_to_linear(primaries),
        );
        self.ctx.release_work_texture(accum);
        self.readback_texture(
            &linear,
            target_width,
            target_height,
            target_width * 8,
            "readback linear f16 encoder",
            (target_width * target_height * 4) as usize,
            |row, out| {
                for pixel in row.chunks_exact(8) {
                    let c = |i: usize| u16::from_ne_bytes([pixel[i], pixel[i + 1]]);
                    let a = f16::from_bits(c(6)).to_f32();
                    for i in [0, 2, 4] {
                        out.push(if a == 1.0 {
                            c(i)
                        } else {
                            f16::from_f32(f16::from_bits(c(i)).to_f32() * a).to_bits()
                        });
                    }
                    out.push(c(6));
                }
            },
        )
        .await
    }

    /// Upload a layer source (ACEScct working space, as produced by shade-io) once
    /// and keep it GPU-resident for `render_preview`. Replaces any previous source
    /// with the same id.
    pub fn set_preview_source(&self, id: TextureId, image: &FloatImage) {
        let texture = self.upload_float_texture(
            &image.pixels,
            image.width,
            image.height,
            "preview source texture",
        );
        self.preview_sources
            .borrow_mut()
            .insert(id, Arc::new(texture));
    }

    pub fn remove_preview_source(&self, id: TextureId) {
        self.preview_sources.borrow_mut().remove(&id);
    }

    /// Render `stack` for `viewport` from GPU-resident sources (`set_preview_source`)
    /// and return display-encoded BGRA8 (`display`: `Srgb` or `DisplayP3`).
    ///
    /// `dirty`: output-pixel rect that changed (e.g. brush stroke bounds). It is
    /// snapped to the `PREVIEW_TILE_SIZE` grid and only that rect is encoded and read
    /// back; `None` returns the full viewport.
    pub async fn render_preview(
        &self,
        stack: &LayerStack,
        canvas_width: u32,
        canvas_height: u32,
        viewport: &PreviewViewport,
        display: &ColorSpace,
        quality: PreviewQuality,
        dirty: Option<PixelRect>,
    ) -> Result<PreviewPixels> {
        for (_, entry) in stack.layers.iter().enumerate().filter(|(i, _)| stack.renders(*i)) {
            if let Layer::Image { texture_id, .. } = &entry.layer {
                if !self.preview_sources.borrow().contains_key(texture_id) {
                    anyhow::bail!("preview source {texture_id} was not uploaded");
                }
            }
        }
        self.mask_textures
            .borrow_mut()
            .retain(|id, _| stack.masks.contains_key(id));
        let rect = match dirty {
            Some(rect) => rect.snap_to_tiles(viewport.width, viewport.height),
            None => PixelRect {
                x: 0,
                y: 0,
                width: viewport.width,
                height: viewport.height,
            },
        };
        let final_accum = self.render_stack_texture(
            stack,
            &|id| self.preview_sources.borrow().get(&id).cloned(),
            canvas_width,
            canvas_height,
            viewport.width,
            viewport.height,
            Some(viewport.region.clone()),
            quality,
        )?;
        let bytes = u64::from(rect.width) * u64::from(rect.height) * 4;
        let readback = match self.preview_readback.take() {
            Some(readback) if readback.capacity >= bytes => readback,
            _ => PreviewReadback::new(&self.ctx.device, bytes),
        };
        self.preview_encode_pipeline.encode(
            &self.ctx,
            &final_accum,
            rect,
            display,
            &readback,
        );
        self.ctx.release_work_texture(final_accum);
        let slice = readback.map.slice(..bytes);
        let (tx, rx) = oneshot::channel();
        slice.map_async(MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.ctx.device.poll(wgpu::Maintain::Wait);
        rx.await??;
        let bgra = slice.get_mapped_range().to_vec();
        readback.map.unmap();
        self.preview_readback.replace(Some(readback));
        Ok(PreviewPixels { rect, bgra })
    }

    /// Mask layer `idx` composites through: its own mask, its group's mask,
    /// or both multiplied.
    pub fn layer_mask_texture(
        &self,
        stack: &LayerStack,
        idx: usize,
    ) -> Option<(Arc<wgpu::Texture>, bool)> {
        let layer = &stack.layers[idx];
        let own = layer.mask.and_then(|id| {
            Some((id, stack.masks.get(&id)?, layer.mask_inverted))
        });
        // An isolated group applies its mask once, when it composites.
        let group = stack.group_of(idx).filter(|&header| !stack.isolates(header));
        let group = group.and_then(|header| {
            let group = &stack.layers[header];
            let id = group.mask?;
            Some((id, stack.masks.get(&id)?, group.mask_inverted))
        });
        match (own, group) {
            (None, None) => None,
            (Some((id, data, inverted)), None) => {
                Some((self.cached_mask_texture(id, data), inverted))
            }
            (None, Some((id, data, inverted))) => {
                Some((self.cached_mask_texture(id, data), inverted))
            }
            (Some((own_id, own, own_inverted)), Some((group_id, group, group_inverted))) => {
                let key = (own_id, group_id, own_inverted, group_inverted);
                let mut cache = self.combined_mask_textures.borrow_mut();
                if let Some((a, b, texture)) = cache.get(&key) {
                    if Arc::ptr_eq(a, &own.pixels) && Arc::ptr_eq(b, &group.pixels) {
                        return Some((texture.clone(), false));
                    }
                }
                assert_eq!(
                    (own.width, own.height),
                    (group.width, group.height),
                    "layer and group masks share the canvas size"
                );
                let pixels: Vec<u8> = own
                    .pixels
                    .iter()
                    .zip(group.pixels.iter())
                    .map(|(&a, &b)| {
                        let a = if own_inverted { 255 - a } else { a };
                        let b = if group_inverted { 255 - b } else { b };
                        ((u16::from(a) * u16::from(b) + 127) / 255) as u8
                    })
                    .collect();
                let texture = Arc::new(upload_mask_texture(
                    &self.ctx.device,
                    &self.ctx.queue,
                    &pixels,
                    own.width,
                    own.height,
                ));
                cache.insert(
                    key,
                    (own.pixels.clone(), group.pixels.clone(), texture.clone()),
                );
                Some((texture, false))
            }
        }
    }

    /// The GPU texture of `mask`, uploaded only when its pixels changed.
    /// Masks of other stacks (other documents, exports) replace entries with
    /// the same id, so the cache holds at most one texture per id.
    pub fn cached_mask_texture(
        &self,
        mask_id: shade_lib::MaskId,
        mask: &shade_lib::MaskData,
    ) -> Arc<wgpu::Texture> {
        let mut cache = self.mask_textures.borrow_mut();
        if let Some((pixels, texture)) = cache.get(&mask_id) {
            if Arc::ptr_eq(pixels, &mask.pixels) {
                return texture.clone();
            }
        }
        let texture = Arc::new(upload_mask_texture(
            &self.ctx.device,
            &self.ctx.queue,
            &mask.pixels,
            mask.width,
            mask.height,
        ));
        cache.insert(mask_id, (mask.pixels.clone(), texture.clone()));
        texture
    }

    fn cached_source_texture(
        &self,
        image_sources: &HashMap<TextureId, FloatImage>,
        id: TextureId,
    ) -> Option<Arc<wgpu::Texture>> {
        let image = image_sources.get(&id)?;
        Some(self.texture_cache.get_or_insert_with(
            TextureCacheKey::from_image(id, image),
            || {
                self.upload_float_texture(
                    &image.pixels,
                    image.width,
                    image.height,
                    "cached image layer texture",
                )
            },
        ))
    }

    fn render_stack_preview_texture(
        &self,
        stack: &LayerStack,
        image_sources: &HashMap<TextureId, FloatImage>,
        canvas_width: u32,
        canvas_height: u32,
        target_width: u32,
        target_height: u32,
        crop: Option<PreviewCrop>,
    ) -> Result<wgpu::Texture> {
        self.render_stack_texture(
            stack,
            &|id| self.cached_source_texture(image_sources, id),
            canvas_width,
            canvas_height,
            target_width,
            target_height,
            crop,
            PreviewQuality::Final,
        )
    }

    fn render_stack_texture(
        &self,
        stack: &LayerStack,
        source_texture: &dyn Fn(TextureId) -> Option<Arc<wgpu::Texture>>,
        canvas_width: u32,
        canvas_height: u32,
        target_width: u32,
        target_height: u32,
        crop: Option<PreviewCrop>,
        quality: PreviewQuality,
    ) -> Result<wgpu::Texture> {
        assert!(target_width > 0, "preview target_width must be > 0");
        assert!(target_height > 0, "preview target_height must be > 0");
        let crop = normalize_preview_crop(crop, canvas_width, canvas_height);
        let current_view = crop.clone();
        // The output frame is the document's crop/canvas region (source-image
        // coordinates), independent of the viewport `crop` (the zoom window).
        let frame = stack.frame_or_full(canvas_width, canvas_height);
        let post_crop_view = PreviewCrop {
            x: frame.x,
            y: frame.y,
            width: frame.width,
            height: frame.height,
        };

        // 1. Create accumulator texture and clear it to the artboard background. Work
        // textures are pooled and reused, so without this clear the first
        // layer's transparent regions (e.g. the margins left by a scaled or
        // rotated image transform) would composite over stale pixels from a
        // previous frame.
        let accum_tex =
            self.ctx
                .acquire_work_texture(target_width, target_height, "accumulator");
        self.ctx.clear_work_texture_with_color(
            &accum_tex,
            stack_background_clear_color(stack.background_color),
        );

        // We accumulate results via a mutable "current accumulator" Texture reference.
        // Because wgpu textures aren't Clone, we keep a Vec and always work with the last.
        let mut accum_owned: Vec<wgpu::Texture> = vec![accum_tex];

        // Tracks which layer index had an ordered prefix of safe ops pre-applied to the
        // full-resolution source image, and how many ops from that prefix must be
        // skipped in the preview-sized pass.
        let mut pre_applied_adj: Option<(usize, usize)> = None;

        // Full-resolution source texture for the most recent image layer.
        // Used by rotated crop layers so they can sample the complete canvas
        // instead of the viewport-cropped accumulator.
        // Stores: (source_size, raw_source_arc, optional_preprocessed_textures)
        let mut full_res_source: Option<(
            wgpu::Extent3d,
            std::sync::Arc<wgpu::Texture>,
            Vec<wgpu::Texture>,
        )> = None;

        // Whether any layer has been composited onto the current accumulator yet.
        let mut composited_any = false;

        // The isolated group being rendered (`LayerStack::isolates`): its header
        // and the outer `composited_any`. Its members composite onto their own
        // transparent accumulator, pushed on `accum_owned` at its bottom member
        // and composited down like a layer at its header.
        let mut group_frame: Option<(usize, bool)> = None;

        // 2. For each visible layer, composite it onto the accumulator.
        for (idx, entry) in stack.layers.iter().enumerate() {
            if let Some(header) = stack.group_of(idx) {
                if group_frame.is_none()
                    && stack.block(header).start == idx
                    && stack.layers[header].visible
                    && stack.isolates(header)
                {
                    let group_accum = self.ctx.acquire_work_texture(
                        target_width,
                        target_height,
                        "group accumulator",
                    );
                    self.ctx
                        .clear_work_texture_with_color(&group_accum, wgpu::Color::TRANSPARENT);
                    accum_owned.push(group_accum);
                    group_frame = Some((header, composited_any));
                    composited_any = false;
                }
            }
            // Composites onto an isolated group's (maybe transparent) accumulator.
            let in_isolated_group = group_frame.is_some_and(|(header, _)| header != idx);

            // The header of the isolated group being rendered composites its
            // members' result like a layer; other group headers render nothing.
            let group_result = if stack.is_group(idx) {
                let Some((_, outer)) = group_frame.filter(|(header, _)| *header == idx) else {
                    continue;
                };
                group_frame = None;
                composited_any = outer;
                Some(accum_owned.pop().expect("an isolated group has its accumulator"))
            } else {
                if !stack.renders(idx) {
                    continue;
                }
                if let Layer::Adjustment { ops } = &entry.layer {
                    if ops.iter().all(is_noop_adjustment_op) {
                        continue;
                    }
                }
                None
            };

            let current_accum = accum_owned.last().unwrap();

            // 2a. Compute layer result texture.
            let layer_result: wgpu::Texture = match (group_result, &entry.layer) {
                (Some(group_result), _) => group_result,
                (None, Layer::Group { .. }) => unreachable!("group headers do not render"),
                (None, Layer::Image {
                    texture_id,
                    transform,
                    ..
                }) => {
                    if let Some(source_texture) = source_texture(*texture_id) {
                        // Pre-apply the longest ordered prefix of ops that is safe to run on
                        // the full-resolution source before crop/downscale. This preserves the
                        // relative order of Tone/Color/Curves/HSL with Glow/Sharpen/Denoise,
                        // so the preview tile matches export for stacks like Tone -> Glow.
                        // Only valid when this image is the first layer composited and the
                        // adjustment is the very next layer that renders: an adjustment
                        // applies to everything below it, so pre-applying it to an image
                        // stacked over others (or below a text layer) would skip those.
                        let next_adj = (quality == PreviewQuality::Final && !composited_any)
                            .then(|| (idx + 1..stack.layers.len()).find(|&j| stack.renders(j)))
                            .flatten()
                            .map(|j| (j, &stack.layers[j]))
                            .filter(|(j, e)| {
                                // Same accumulator: an adjustment in an isolated
                                // group never reaches an image outside it.
                                stack.isolated_group_of(*j) == stack.isolated_group_of(idx)
                                    && e.mask.is_none()
                                    && stack
                                        .group_of(*j)
                                        .is_none_or(|header| stack.layers[header].mask.is_none())
                                    && e.opacity == 1.0
                                    && e.blend_mode == shade_lib::BlendMode::Normal
                                    && matches!(e.layer, Layer::Adjustment { .. })
                            });

                        let mut preprocess_owned: Vec<wgpu::Texture> = Vec::new();
                        if let Some((adj_idx, adj_entry)) = next_adj {
                            if let Layer::Adjustment { ops } = &adj_entry.layer {
                                let mut pre_applied_op_count = 0usize;
                                for op in ops.iter() {
                                    let tex_in = preprocess_owned
                                        .last()
                                        .map(|t| t as &wgpu::Texture)
                                        .unwrap_or(&*source_texture);
                                    let output = match op {
                                        AdjustmentOp::Tone {
                                            exposure,
                                            contrast,
                                            blacks,
                                            whites,
                                            highlights,
                                            shadows,
                                            gamma,
                                        } => Some(self.tone_pipeline.process(
                                            &self.ctx,
                                            tex_in,
                                            ToneParams {
                                                exposure: *exposure,
                                                contrast: *contrast,
                                                blacks: *blacks,
                                                whites: *whites,
                                                highlights: *highlights,
                                                shadows: *shadows,
                                                gamma: *gamma,
                                                _pad: 0.0,
                                            },
                                        )?),
                                        AdjustmentOp::Curves {
                                            lut_r,
                                            lut_g,
                                            lut_b,
                                            lut_master,
                                            per_channel,
                                            control_points: _,
                                        } => Some(self.curves_pipeline.process(
                                            &self.ctx,
                                            tex_in,
                                            lut_r,
                                            lut_g,
                                            lut_b,
                                            lut_master,
                                            *per_channel,
                                        )?),
                                        AdjustmentOp::LsCurve {
                                            lut,
                                            control_points: _,
                                        } => Some(
                                            self.ls_curve_pipeline
                                                .process(&self.ctx, tex_in, lut)?,
                                        ),
                                        AdjustmentOp::Color(params) => Some(
                                            self.color_pipeline
                                                .process(&self.ctx, tex_in, *params)?,
                                        ),
                                        AdjustmentOp::Hsl(params) => Some(
                                            self.hsl_pipeline
                                                .process(&self.ctx, tex_in, *params)?,
                                        ),
                                        AdjustmentOp::Denoise(params) => {
                                            if (params.luma_strength > 0.0
                                                || params.chroma_strength > 0.0)
                                                && self.denoise_pipeline.is_some()
                                            {
                                                let effect_space =
                                                    texture_to_reference_effect_space(
                                                        tex_in.size().width,
                                                        tex_in.size().height,
                                                        canvas_width,
                                                        canvas_height,
                                                    );
                                                Some(
                                                    self.denoise_pipeline
                                                        .as_ref()
                                                        .unwrap()
                                                        .process(
                                                            &self.ctx,
                                                            tex_in,
                                                            *params,
                                                            effect_space,
                                                        ),
                                                )
                                            } else {
                                                None
                                            }
                                        }
                                        AdjustmentOp::Sharpen(params) => {
                                            if params.amount > 0.0 {
                                                let effect_space =
                                                    texture_to_reference_effect_space(
                                                        tex_in.size().width,
                                                        tex_in.size().height,
                                                        canvas_width,
                                                        canvas_height,
                                                    );
                                                Some(self.sharpen2_pipeline.process(
                                                    &self.ctx,
                                                    tex_in,
                                                    *params,
                                                    effect_space,
                                                ))
                                            } else {
                                                None
                                            }
                                        }
                                        AdjustmentOp::Glow(params) => {
                                            if params.amount > 0.0 {
                                                let effect_space =
                                                    texture_to_reference_effect_space(
                                                        tex_in.size().width,
                                                        tex_in.size().height,
                                                        canvas_width,
                                                        canvas_height,
                                                    );
                                                Some(self.glow_pipeline.process(
                                                    &self.ctx,
                                                    tex_in,
                                                    *params,
                                                    effect_space,
                                                )?)
                                            } else {
                                                None
                                            }
                                        }
                                        AdjustmentOp::Vignette(_)
                                        | AdjustmentOp::Grain(_) => {
                                            break;
                                        }
                                    };
                                    if let Some(output) = output {
                                        preprocess_owned.push(output);
                                    }
                                    pre_applied_op_count += 1;
                                }
                                if pre_applied_op_count > 0 {
                                    pre_applied_adj =
                                        Some((adj_idx, pre_applied_op_count));
                                }
                            }
                        }

                        let crop_input = preprocess_owned
                            .last()
                            .map(|t| t as &wgpu::Texture)
                            .unwrap_or(&*source_texture);
                        let src_size = crop_input.size();
                        // Map the image layer's affine transform (translate,
                        // per-axis scale, rotation about the image center) into
                        // the crop pipeline's sampling uniform. The shader maps
                        // each output canvas pixel back to a source texel via:
                        //   rot = pivot + R(-θ)·(canvas - pivot)
                        //   src = (rot - in_origin) / in_extent
                        // Choosing pivot = center + translation, in_extent =
                        // src·scale and in_origin = center·(1-scale) + translation
                        // realises canvas = center + R(θ)·S·(s - center) + t,
                        // with out-of-[0,1] source coords rendered transparent
                        // (so a scaled/rotated image leaves clean transparent
                        // margins inside the frame).
                        let src_w = src_size.width as f32;
                        let src_h = src_size.height as f32;
                        let center_x = src_w * 0.5;
                        let center_y = src_h * 0.5;
                        // AffineTransform::identity() uses unit scale; guard
                        // against a degenerate zero scale collapsing the image.
                        let scale_x = if transform.scale_x == 0.0 {
                            1.0
                        } else {
                            transform.scale_x
                        };
                        let scale_y = if transform.scale_y == 0.0 {
                            1.0
                        } else {
                            transform.scale_y
                        };
                        let image_result = self.crop_pipeline.process_to_size(
                            &self.ctx,
                            crop_input,
                            target_width,
                            target_height,
                            CropUniform {
                                out_x: current_view.x,
                                out_y: current_view.y,
                                out_width: current_view.width,
                                out_height: current_view.height,
                                pivot_x: center_x + transform.tx,
                                pivot_y: center_y + transform.ty,
                                in_x: center_x * (1.0 - scale_x) + transform.tx,
                                in_y: center_y * (1.0 - scale_y) + transform.ty,
                                in_width: src_w * scale_x,
                                in_height: src_h * scale_y,
                                cos_r: transform.rotation.cos(),
                                sin_r: transform.rotation.sin(),
                            },
                        )?;
                        if let Some((_, _, textures)) = full_res_source.take() {
                            for texture in textures {
                                self.ctx.release_work_texture(texture);
                            }
                        }
                        full_res_source =
                            Some((src_size, source_texture.clone(), preprocess_owned));
                        image_result
                    } else {
                        // No source image: skip this layer.
                        continue;
                    }
                }
                (None, Layer::Adjustment { ops }) => {
                    // Post-crop effects use the logical crop frame from the stack.
                    // Preview tiles are just a window into that frame, not a crop of their own.
                    let (vignette_uv_offset, vignette_uv_scale) =
                        view_uv_mapping(&current_view, &post_crop_view);
                    let pre_applied_op_count = match pre_applied_adj {
                        Some((adj_idx, op_count)) if adj_idx == idx => op_count,
                        _ => 0,
                    };
                    let effect_space = preview_effect_space(
                        &current_view,
                        current_accum.size().width,
                        current_accum.size().height,
                        canvas_width,
                        canvas_height,
                    );
                    self.render_texture_with_ops(
                        current_accum,
                        &ops[pre_applied_op_count..],
                        vignette_uv_offset,
                        vignette_uv_scale,
                        effect_space,
                        None,
                    )?
                }
                (None, Layer::Text {
                    content,
                    style,
                    transform,
                }) => {
                    let result = self.render_text_layer(
                        stack,
                        content,
                        style,
                        transform,
                        canvas_width,
                        canvas_height,
                        target_width,
                        target_height,
                        &current_view,
                    )?;
                    match result {
                        Some(tex) => tex,
                        // Empty content / all-whitespace: nothing to draw, the
                        // layer is effectively transparent — skip composite.
                        None => continue,
                    }
                }
            };

            // 2b. Optional mask texture, uploaded at its native (full canvas)
            // resolution. The composite shader projects each output texel through
            // `crop` into mask space and bilinearly samples it, so the mask is no
            // longer pre-resampled to the preview size with nearest-neighbour.
            let (mask_tex_opt, invert_mask) =
                match self.layer_mask_texture(stack, idx) {
                    Some((texture, inverted)) => (Some(texture), inverted),
                    None => (None, false),
                };

            // 2c. Build composite params. Inside an isolated group the target may
            // be transparent, so layers composite with a straight-alpha "over"
            // and adjustments keep the target's alpha (shader flag bits 2 and 3).
            let is_adjustment = matches!(entry.layer, Layer::Adjustment { .. });
            let mask_flags = u32::from(mask_tex_opt.is_some())
                | (u32::from(invert_mask) << 1)
                | (u32::from(in_isolated_group) << 2)
                | (u32::from(in_isolated_group && is_adjustment) << 3);
            // Only the text pipeline writes a premultiplied layer texture; every
            // other layer type ends up with straight-alpha ACEScct pixels.
            let layer_premultiplied = matches!(entry.layer, Layer::Text { .. }) as u32;
            let composite_params = CompositeUniform {
                opacity: entry.opacity,
                blend_mode: entry.blend_mode.to_u32(),
                mask_flags,
                layer_premultiplied,
                crop: [crop.x, crop.y, crop.width, crop.height],
            };

            // 2d. Composite.
            let new_accum = self.composite_pipeline.process(
                &self.ctx,
                current_accum,
                &layer_result,
                mask_tex_opt.as_deref(),
                composite_params,
            )?;
            self.ctx.release_work_texture(layer_result);
            if let Some(previous_accum) = accum_owned.pop() {
                self.ctx.release_work_texture(previous_accum);
            }
            accum_owned.push(new_accum);
            composited_any = true;
        }

        if let Some((_, _, textures)) = full_res_source.take() {
            for texture in textures {
                self.ctx.release_work_texture(texture);
            }
        }

        // 3. Read back the final accumulator.
        let final_accum = accum_owned
            .pop()
            .expect("preview accumulator texture should exist");
        Ok(final_accum)
    }

    /// Stamp a brush onto a mask pixel buffer in-place.
    pub async fn apply_brush_stamp(
        &self,
        mask_pixels: &mut Vec<u8>,
        width: u32,
        height: u32,
        center_x: f32,
        center_y: f32,
        radius: f32,
        hardness: f32,
        pressure: f32,
        erase: bool,
    ) -> Result<()> {
        let brush_stamp_pipeline =
            self.brush_stamp_pipeline.as_ref().ok_or_else(|| {
                anyhow::anyhow!("brush stamping is unavailable on this GPU backend")
            })?;
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;

        // Upload current mask as a read-write Rgba8Unorm texture.
        let mask_tex = create_rw_mask_texture(device, queue, mask_pixels, width, height);

        let params = BrushStampUniform {
            center_x,
            center_y,
            radius,
            hardness,
            pressure,
            erase: if erase { 1 } else { 0 },
            _pad0: 0.0,
            _pad1: 0.0,
        };

        brush_stamp_pipeline.stamp(&self.ctx, &mask_tex, params)?;

        // Read back — but the texture is Rgba8Unorm (4 bytes per pixel); extract R channel.
        let rgba_bytes = self
            .readback_rgba8_texture(&mask_tex, width, height)
            .await?;
        mask_pixels.clear();
        mask_pixels.reserve((width * height) as usize);
        for chunk in rgba_bytes.chunks_exact(4) {
            mask_pixels.push(chunk[0]); // R channel = mask value
        }

        Ok(())
    }

    /// Lay out, rasterize and place a single text layer.
    ///
    /// Returns `None` when there is nothing renderable (empty content,
    /// all-whitespace, or no font registered) so the caller can skip the
    /// composite pass entirely. Otherwise returns the `target_width × target_height`
    /// Rgba16Float texture produced by [`TextPipeline::process`], suitable for
    /// the existing [`CompositePipeline`] input contract.
    fn render_text_layer(
        &self,
        stack: &LayerStack,
        content: &TextContent,
        style: &TextStyle,
        transform: &AffineTransform,
        canvas_width: u32,
        canvas_height: u32,
        target_width: u32,
        target_height: u32,
        current_view: &PreviewCrop,
    ) -> Result<Option<wgpu::Texture>> {
        // V1: build a fresh layout engine per call. Caching by `stack.generation`
        // is a follow-up; a poster with frequent edits will pay an FT/HB
        // re-init cost (~10ms typical) per Text layer per render.
        // Engine construction can fail (corrupt font blob); shaping can fail
        // when cosmic-text's internal script fallback aborts. Either way,
        // skip the layer — the rest of the stack should still render.
        let mut engine = match TextLayoutEngine::new(&stack.fonts) {
            Ok(e) => e,
            Err(err) => {
                log::warn!("text layer skipped: {err}");
                return Ok(None);
            }
        };
        let placed_raw = match engine.layout(content, style) {
            Ok(p) => p,
            Err(err) => {
                log::warn!("text layer skipped: {err}");
                return Ok(None);
            }
        };
        if placed_raw.is_empty() {
            return Ok(None);
        }

        let text_bounds = match compute_text_aabb(&placed_raw) {
            Some(bounds) => bounds,
            None => return Ok(None),
        };
        let placed = placed_raw;

        // Extract outlines for each unique (font_id, glyph_id) and pack the
        // shared GPU storage buffers. Whitespace glyphs (no curves) are not
        // registered — their corresponding instances are filtered below so
        // the draw call stays tight.
        let mut buffer_layout = GlyphBufferLayout::new();
        for p in &placed {
            if buffer_layout
                .meta_index(p.font_id, p.glyph_id, p.weight)
                .is_some()
            {
                continue;
            }
            let entry = stack.fonts.get(&p.font_id).ok_or_else(|| {
                anyhow::anyhow!(
                    "font_id {} referenced by placed glyph but not registered on the stack",
                    p.font_id
                )
            })?;
            // The `wght` axis is applied here, at outline extraction: a variable
            // font yields a distinct outline per weight. Must match the weight
            // the layout stage used to correct advances, or glyph shapes and
            // spacing disagree.
            let glyph = outline_glyph(
                &entry.blob,
                p.glyph_id,
                p.weight,
                DEFAULT_BANDS_PER_AXIS,
                DEFAULT_BANDS_PER_AXIS,
            )?;
            if glyph.curves.is_empty() {
                continue;
            }
            buffer_layout.add_glyph(p.font_id, p.glyph_id, p.weight, &glyph);
        }

        let renderable: Vec<PlacedGlyph> = placed
            .into_iter()
            .filter(|p| {
                buffer_layout
                    .meta_index(p.font_id, p.glyph_id, p.weight)
                    .is_some()
            })
            .collect();
        if renderable.is_empty() {
            return Ok(None);
        }

        // Rasterize at canvas resolution — texels map 1:1 to image-pixel
        // coordinates, so glyph pen positions are texel indices. This keeps
        // the text pipeline target-resolution-agnostic; placement within the
        // preview is decided by the resample step below.
        let instances = buffer_layout.build_instances(&renderable)?;
        let canvas_tex = self.text_pipeline.process(
            &self.ctx,
            &buffer_layout,
            &instances,
            canvas_width,
            canvas_height,
        )?;

        // Debug: dump the rasterized text canvas to disk when
        // `SHADE_DEBUG_TEXT_DUMP` is set. The output is the raw pre-resample
        // glyph buffer — if visual artifacts are present here, the bug is in
        // the rasterizer, not in the downstream resample or composite.
        if std::env::var_os("SHADE_DEBUG_TEXT_DUMP").is_some() {
            let _ = self.dump_rgba16f_texture(
                &canvas_tex,
                canvas_width,
                canvas_height,
                "/tmp/shade-text-canvas",
            );
        }
        let scale_x = if transform.scale_x == 0.0 {
            1.0
        } else {
            transform.scale_x
        };
        let scale_y = if transform.scale_y == 0.0 {
            1.0
        } else {
            transform.scale_y
        };
        let text_center_x = text_bounds.x + text_bounds.width * 0.5;
        let text_center_y = text_bounds.y + text_bounds.height * 0.5;

        // Resample/position the canvas-sized text texture onto the current
        // view rect — same call shape `Layer::Image` uses above, so text
        // tracks crops and preview downscale identically.
        let positioned = self.crop_pipeline.process_to_size(
            &self.ctx,
            &canvas_tex,
            target_width,
            target_height,
            CropUniform {
                out_x: current_view.x,
                out_y: current_view.y,
                out_width: current_view.width,
                out_height: current_view.height,
                pivot_x: text_center_x + transform.tx,
                pivot_y: text_center_y + transform.ty,
                in_x: text_center_x * (1.0 - scale_x) + transform.tx,
                in_y: text_center_y * (1.0 - scale_y) + transform.ty,
                in_width: canvas_width as f32 * scale_x,
                in_height: canvas_height as f32 * scale_y,
                cos_r: transform.rotation.cos(),
                sin_r: transform.rotation.sin(),
            },
        )?;
        self.ctx.release_work_texture(canvas_tex);
        Ok(Some(positioned))
    }

    /// Apply a GPU colour transform to an existing texture.
    /// Use for viewport display: after compositing, transform linear sRGB → display space.
    pub fn apply_color_transform(
        &self,
        input_tex: &wgpu::Texture,
        uniform: ColorTransformUniform,
    ) -> wgpu::Texture {
        self.color_transform_pipeline
            .process(&self.ctx, input_tex, uniform)
    }

    // ── Internal helpers ──────────────────────────────────────────────────────

    fn upload_float_texture(
        &self,
        pixels: &[f32],
        width: u32,
        height: u32,
        label: &str,
    ) -> wgpu::Texture {
        let texture = self.ctx.device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: INTERNAL_TEXTURE_FORMAT,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC
                | TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let data = rgba_f32_to_f16_bytes(pixels);
        self.ctx.queue.write_texture(
            ImageCopyTexture {
                texture: &texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            &data,
            ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(width * 8),
                rows_per_image: Some(height),
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        texture
    }

    fn acquire_readback_buffer(&self, size: u64, label: &'static str) -> wgpu::Buffer {
        {
            let mut pool = self
                .readback_buffer_pool
                .lock()
                .expect("readback buffer pool poisoned");
            if let Some(buffer) = pool.buffers.get_mut(&size).and_then(Vec::pop) {
                if pool.buffers.get(&size).is_some_and(Vec::is_empty) {
                    pool.buffers.remove(&size);
                }
                pool.bytes -= size;
                return buffer;
            }
        }
        self.ctx.device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Synchronous readback + dump of an rgba16float texture to disk as two
    /// PPM files (RGB + alpha). Used only when `SHADE_DEBUG_TEXT_DUMP` is
    /// set — has no callers in production code paths.
    fn dump_rgba16f_texture(
        &self,
        tex: &wgpu::Texture,
        width: u32,
        height: u32,
        base_path: &str,
    ) -> Result<()> {
        use std::io::Write;
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let unpadded_bytes_per_row = width * 8; // rgba16f = 8 B / pixel
        let padded_bytes_per_row =
            align_up(unpadded_bytes_per_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf_size = (padded_bytes_per_row * height) as u64;
        let buf = device.create_buffer(&BufferDescriptor {
            label: Some("text dump readback"),
            size: buf_size,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_texture_to_buffer(
            ImageCopyTexture {
                texture: tex,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            ImageCopyBuffer {
                buffer: &buf,
                layout: ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(std::iter::once(encoder.finish()));
        let slice = buf.slice(..);
        let done = std::sync::Arc::new(std::sync::Mutex::new(
            None::<Result<(), wgpu::BufferAsyncError>>,
        ));
        let done_clone = done.clone();
        slice.map_async(MapMode::Read, move |r| {
            *done_clone.lock().unwrap() = Some(r);
        });
        device.poll(wgpu::Maintain::Wait);
        if let Some(Err(e)) = done.lock().unwrap().take() {
            return Err(anyhow::anyhow!("text dump map_async failed: {e:?}"));
        }
        let mapped = slice.get_mapped_range();

        // RGB PPM (P6) — show what was actually rasterized, raw values clamped
        // to [0, 1]. Premultiplied ACEScct, so white text renders ~141 grey;
        // we just want to see stripe patterns, not pretty colours.
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        let mut alpha = Vec::with_capacity((width * height) as usize);
        for row in 0..height {
            let off = (row * padded_bytes_per_row) as usize;
            for col in 0..width {
                let p = off + (col * 8) as usize;
                let r = f16::from_le_bytes([mapped[p], mapped[p + 1]]).to_f32();
                let g = f16::from_le_bytes([mapped[p + 2], mapped[p + 3]]).to_f32();
                let b = f16::from_le_bytes([mapped[p + 4], mapped[p + 5]]).to_f32();
                let a = f16::from_le_bytes([mapped[p + 6], mapped[p + 7]]).to_f32();
                rgb.push((r.clamp(0.0, 1.0) * 255.0) as u8);
                rgb.push((g.clamp(0.0, 1.0) * 255.0) as u8);
                rgb.push((b.clamp(0.0, 1.0) * 255.0) as u8);
                alpha.push((a.clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
        drop(mapped);
        buf.unmap();

        let mut f_rgb = std::fs::File::create(format!("{base_path}.rgb.ppm"))?;
        write!(f_rgb, "P6\n{width} {height}\n255\n")?;
        f_rgb.write_all(&rgb)?;

        let mut f_a = std::fs::File::create(format!("{base_path}.alpha.pgm"))?;
        write!(f_a, "P5\n{width} {height}\n255\n")?;
        f_a.write_all(&alpha)?;

        log::warn!(
            "SHADE_DEBUG_TEXT_DUMP: wrote {base_path}.rgb.ppm and .alpha.pgm ({width}x{height})"
        );
        Ok(())
    }

    fn release_readback_buffer(&self, size: u64, buffer: wgpu::Buffer) {
        if size > READBACK_BUFFER_POOL_BUDGET_BYTES {
            return;
        }
        let mut pool = self
            .readback_buffer_pool
            .lock()
            .expect("readback buffer pool poisoned");
        pool.buffers.entry(size).or_default().push(buffer);
        pool.lru.push_back(size);
        pool.bytes += size;
        trim_readback_buffer_pool(&mut pool);
    }

    fn clear_readback_buffer_pool(&self) {
        let mut pool = self
            .readback_buffer_pool
            .lock()
            .expect("readback buffer pool poisoned");
        pool.buffers.clear();
        pool.lru.clear();
        pool.bytes = 0;
    }

    async fn readback_texture<T, F>(
        &self,
        tex: &wgpu::Texture,
        width: u32,
        height: u32,
        unpadded_bytes_per_row: u32,
        label: &'static str,
        output_capacity: usize,
        mut decode_row: F,
    ) -> Result<Vec<T>>
    where
        F: FnMut(&[u8], &mut Vec<T>),
    {
        let device = &self.ctx.device;
        let queue = &self.ctx.queue;
        let padded_bytes_per_row =
            align_up(unpadded_bytes_per_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback_buffer_size = (padded_bytes_per_row * height) as u64;
        let readback_buffer = self.acquire_readback_buffer(readback_buffer_size, label);
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(label),
            });
        encoder.copy_texture_to_buffer(
            ImageCopyTexture {
                texture: tex,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            ImageCopyBuffer {
                buffer: &readback_buffer,
                layout: ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(std::iter::once(encoder.finish()));
        let buffer_slice = readback_buffer.slice(..);
        let (tx, rx) = oneshot::channel();
        buffer_slice.map_async(MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.await??;
        let mapped = buffer_slice.get_mapped_range();
        let mut result = Vec::with_capacity(output_capacity);
        for row in 0..height {
            let row_start = (row * padded_bytes_per_row) as usize;
            let row_end = row_start + unpadded_bytes_per_row as usize;
            decode_row(&mapped[row_start..row_end], &mut result);
        }
        drop(mapped);
        readback_buffer.unmap();
        self.release_readback_buffer(readback_buffer_size, readback_buffer);
        Ok(result)
    }

    async fn readback_texture_bytes(
        &self,
        tex: &wgpu::Texture,
        width: u32,
        height: u32,
        unpadded_bytes_per_row: u32,
        label: &'static str,
    ) -> Result<Vec<u8>> {
        self.readback_texture(
            tex,
            width,
            height,
            unpadded_bytes_per_row,
            label,
            (unpadded_bytes_per_row * height) as usize,
            |row, result| result.extend_from_slice(row),
        )
        .await
    }

    async fn readback_rgba8_texture(
        &self,
        tex: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        self.readback_texture_bytes(
            tex,
            width,
            height,
            width * 4,
            "readback rgba8 encoder",
        )
        .await
    }

    /// Read back the pixels of a float work texture to CPU memory and quantize to preview RGBA8.
    async fn readback_work_texture_to_u8(
        &self,
        tex: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        let rgb_lut = acescct_to_srgb_u8_lut_from_f16();
        let alpha_lut = preview_alpha_u8_lut_from_f16();
        self.readback_texture(
            tex,
            width,
            height,
            width * 8,
            "readback f16 encoder",
            (width * height * 4) as usize,
            |row, rgba| {
                for pixel in row.chunks_exact(8) {
                    let r = u16::from_ne_bytes([pixel[0], pixel[1]]);
                    let g = u16::from_ne_bytes([pixel[2], pixel[3]]);
                    let b = u16::from_ne_bytes([pixel[4], pixel[5]]);
                    let a = u16::from_ne_bytes([pixel[6], pixel[7]]);
                    rgba.push(rgb_lut[r as usize]);
                    rgba.push(rgb_lut[g as usize]);
                    rgba.push(rgb_lut[b as usize]);
                    rgba.push(alpha_lut[a as usize]);
                }
            },
        )
        .await
    }

    async fn readback_work_texture_to_preview_u8(
        &self,
        tex: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>> {
        let srgb_lut = preview_srgb_lut();
        let alpha_lut = preview_alpha_u8_lut_from_f16();
        self.readback_texture(
            tex,
            width,
            height,
            width * 8,
            "readback preview f16 encoder",
            (width * height * 4) as usize,
            |row, rgba| {
                for pixel in row.chunks_exact(8) {
                    let r = u16::from_ne_bytes([pixel[0], pixel[1]]);
                    let g = u16::from_ne_bytes([pixel[2], pixel[3]]);
                    let b = u16::from_ne_bytes([pixel[4], pixel[5]]);
                    let a = u16::from_ne_bytes([pixel[6], pixel[7]]);
                    let (linear_r, linear_g, linear_b) =
                        ColorMatrix3x3::AP1_TO_LINEAR_SRGB.apply(
                            acescct_to_linear_f32(f16::from_bits(r).to_f32()),
                            acescct_to_linear_f32(f16::from_bits(g).to_f32()),
                            acescct_to_linear_f32(f16::from_bits(b).to_f32()),
                        );
                    rgba.push(linear_to_srgb_u8(linear_r.max(0.0), srgb_lut));
                    rgba.push(linear_to_srgb_u8(linear_g.max(0.0), srgb_lut));
                    rgba.push(linear_to_srgb_u8(linear_b.max(0.0), srgb_lut));
                    rgba.push(alpha_lut[a as usize]);
                }
            },
        )
        .await
    }

    async fn readback_work_texture_to_f32(
        &self,
        tex: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<f32>> {
        self.readback_texture(
            tex,
            width,
            height,
            width * 8,
            "readback float encoder",
            (width * height * 4) as usize,
            |row, rgba| {
                for chunk in row.chunks_exact(2) {
                    let bits = u16::from_ne_bytes([chunk[0], chunk[1]]);
                    rgba.push(f16::from_bits(bits).to_f32());
                }
            },
        )
        .await
    }
}

fn trim_readback_buffer_pool(pool: &mut ReadbackBufferPool) {
    while pool.bytes > READBACK_BUFFER_POOL_BUDGET_BYTES {
        let size = pool
            .lru
            .pop_front()
            .expect("readback buffer pool lru must contain evictable buffer");
        let Some(buffers) = pool.buffers.get_mut(&size) else {
            continue;
        };
        if buffers.pop().is_none() {
            continue;
        }
        pool.bytes -= size;
        if buffers.is_empty() {
            pool.buffers.remove(&size);
        }
    }
}

fn normalize_preview_crop(
    crop: Option<PreviewCrop>,
    canvas_width: u32,
    canvas_height: u32,
) -> PreviewCrop {
    // The viewport window may extend beyond the source image (negative origin or
    // dimensions past the canvas) to support an expanded frame / canvas. Areas
    // outside the source are sampled as transparent, so only a positive extent is
    // enforced here — no clamping to canvas bounds.
    let mut crop = crop.unwrap_or(PreviewCrop {
        x: 0.0,
        y: 0.0,
        width: canvas_width as f32,
        height: canvas_height as f32,
    });
    crop.width = crop.width.max(1.0);
    crop.height = crop.height.max(1.0);
    crop
}

fn full_texture_effect_space(texture: &wgpu::Texture) -> EffectSpace {
    let size = texture.size();
    texture_to_reference_effect_space(size.width, size.height, size.width, size.height)
}

fn texture_to_reference_effect_space(
    texture_width: u32,
    texture_height: u32,
    reference_width: u32,
    reference_height: u32,
) -> EffectSpace {
    EffectSpace {
        origin_x: 0.0,
        origin_y: 0.0,
        step_x: reference_width as f32 / texture_width as f32,
        step_y: reference_height as f32 / texture_height as f32,
        reference_width: reference_width as f32,
        reference_height: reference_height as f32,
    }
}

fn preview_effect_space(
    view: &PreviewCrop,
    output_width: u32,
    output_height: u32,
    reference_width: u32,
    reference_height: u32,
) -> EffectSpace {
    EffectSpace {
        origin_x: view.x,
        origin_y: view.y,
        step_x: view.width / output_width as f32,
        step_y: view.height / output_height as f32,
        reference_width: reference_width as f32,
        reference_height: reference_height as f32,
    }
}

fn view_uv_mapping(
    sampled_view: &PreviewCrop,
    frame_view: &PreviewCrop,
) -> ((f32, f32), (f32, f32)) {
    assert!(frame_view.width > 0.0, "frame_view.width must be > 0");
    assert!(frame_view.height > 0.0, "frame_view.height must be > 0");
    (
        (
            (sampled_view.x - frame_view.x) / frame_view.width,
            (sampled_view.y - frame_view.y) / frame_view.height,
        ),
        (
            sampled_view.width / frame_view.width,
            sampled_view.height / frame_view.height,
        ),
    )
}

fn is_noop_adjustment_op(op: &AdjustmentOp) -> bool {
    match op {
        AdjustmentOp::Tone {
            exposure,
            contrast,
            blacks,
            whites,
            highlights,
            shadows,
            gamma,
        } => {
            *exposure == 0.0
                && *contrast == 0.0
                && *blacks == 0.0
                && *whites == 0.0
                && *highlights == 0.0
                && *shadows == 0.0
                && *gamma == 1.0
        }
        AdjustmentOp::Curves { control_points, .. } => control_points.is_none(),
        AdjustmentOp::LsCurve { control_points, .. } => control_points.is_none(),
        // Saturation is a multiplier: neutral is 1.0. Testing it against 0.0 skipped a
        // full desaturation and ran an identity pass in its place.
        AdjustmentOp::Color(params) => params.is_neutral(),
        AdjustmentOp::Vignette(params) => params.amount == 0.0,
        AdjustmentOp::Sharpen(params) => params.amount == 0.0,
        AdjustmentOp::Grain(params) => params.amount == 0.0,
        AdjustmentOp::Glow(params) => params.amount == 0.0,
        AdjustmentOp::Hsl(params) => *params == HslParams::default(),
        AdjustmentOp::Denoise(params) => {
            params.luma_strength == 0.0 && params.chroma_strength == 0.0
        }
    }
}

fn rgba_f32_to_f16_bytes(pixels: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(pixels.len() * 2);
    for channel in pixels {
        bytes.extend_from_slice(&f16::from_f32(*channel).to_bits().to_ne_bytes());
    }
    bytes
}

fn stack_background_clear_color(color: Option<[f32; 4]>) -> wgpu::Color {
    let Some([r, g, b, a]) = color else {
        return wgpu::Color::TRANSPARENT;
    };
    let (ap1_r, ap1_g, ap1_b) = ColorMatrix3x3::LINEAR_SRGB_TO_AP1.apply(
        srgb_to_linear(r.clamp(0.0, 1.0)),
        srgb_to_linear(g.clamp(0.0, 1.0)),
        srgb_to_linear(b.clamp(0.0, 1.0)),
    );
    wgpu::Color {
        r: linear_to_acescct_channel(ap1_r) as f64,
        g: linear_to_acescct_channel(ap1_g) as f64,
        b: linear_to_acescct_channel(ap1_b) as f64,
        a: a.clamp(0.0, 1.0) as f64,
    }
}

fn acescct_to_linear_f32(v: f32) -> f32 {
    if v < 0.155_251_141_6 {
        (v - 0.072_905_534_2) / 10.540_237_74
    } else {
        f32::powf(2.0, v * 17.52 - 9.72)
    }
}

fn linear_to_srgb_display(value: f32) -> f32 {
    let positive = value.max(0.0);
    if positive <= 0.0031308 {
        positive * 12.92
    } else {
        1.055 * positive.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_to_srgb_u8(value: f32, lut: &[f32; PREVIEW_SRGB_LUT_SIZE + 1]) -> u8 {
    let clamped = value.clamp(0.0, 1.0);
    let scaled = clamped * PREVIEW_SRGB_LUT_SIZE as f32;
    let index = scaled as usize;
    let fraction = scaled - index as f32;
    let lower = lut[index];
    let upper = lut[index.min(PREVIEW_SRGB_LUT_SIZE - 1) + 1];
    ((lower + (upper - lower) * fraction) * 255.0).round() as u8
}

fn preview_srgb_lut() -> &'static [f32; PREVIEW_SRGB_LUT_SIZE + 1] {
    static LUT: OnceLock<[f32; PREVIEW_SRGB_LUT_SIZE + 1]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|index| {
            linear_to_srgb_display(index as f32 / PREVIEW_SRGB_LUT_SIZE as f32)
        })
    })
}

/// LUT from f16 bit-pattern → sRGB u8, treating input as ACEScct working-space.
/// Decodes ACEScct → linear then applies the sRGB OETF. The AP1→sRGB gamut matrix
/// is skipped for per-channel speed; neutral greys are exact, saturated wide-gamut
/// colours have a small hue shift which is acceptable for live preview.
fn acescct_to_srgb_u8_lut_from_f16() -> &'static [u8; 65536] {
    static LUT: OnceLock<Box<[u8; 65536]>> = OnceLock::new();
    LUT.get_or_init(|| {
        let srgb_lut = preview_srgb_lut();
        Box::new(std::array::from_fn(|bits| {
            let acescct = f16::from_bits(bits as u16).to_f32();
            let linear = acescct_to_linear_f32(acescct).max(0.0);
            linear_to_srgb_u8(linear, srgb_lut)
        }))
    })
}

fn preview_alpha_u8_lut_from_f16() -> &'static [u8; 65536] {
    static LUT: OnceLock<Box<[u8; 65536]>> = OnceLock::new();
    LUT.get_or_init(|| {
        Box::new(std::array::from_fn(|bits| {
            let value = f16::from_bits(bits as u16).to_f32();
            (value.clamp(0.0, 1.0) * 255.0).round() as u8
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::{
        acescct_to_linear_f32, acescct_to_srgb_u8_lut_from_f16, normalize_preview_crop,
        view_uv_mapping, FloatImage, PreviewCrop, Renderer,
    };
    use shade_lib::{
        AdjustmentOp, ColorSpace, ColorTransformUniform, Frame, GlowParams, LayerStack,
        MaskData, TextureId, ToneParams, VignetteParams,
    };
    use std::collections::HashMap;

    #[test]
    fn normalize_preview_crop_allows_out_of_bounds() {
        let crop = normalize_preview_crop(
            Some(PreviewCrop {
                x: -50.0,
                y: 90.0,
                width: 400.0,
                height: 50.0,
            }),
            200,
            100,
        );

        assert_eq!(crop.x, -50.0);
        assert_eq!(crop.y, 90.0);
        assert_eq!(crop.width, 400.0);
        assert_eq!(crop.height, 50.0);
    }

    #[test]
    fn view_uv_mapping_uses_post_crop_frame_not_preview_tile() {
        let sampled_view = PreviewCrop {
            x: 3.0,
            y: 4.0,
            width: 2.0,
            height: 3.0,
        };
        let frame_view = PreviewCrop {
            x: 2.0,
            y: 2.0,
            width: 8.0,
            height: 10.0,
        };

        let (offset, scale) = view_uv_mapping(&sampled_view, &frame_view);

        assert_eq!(offset, (0.125, 0.2));
        assert_eq!(scale, (0.25, 0.3));
    }

    async fn renderer_or_skip() -> Option<Renderer> {
        match Renderer::new().await {
            Ok(renderer) => Some(renderer),
            Err(error)
                if error.to_string().contains("No suitable wgpu adapter found") =>
            {
                eprintln!("skipping GPU test: {error}");
                None
            }
            Err(error) => panic!("failed to create renderer: {error}"),
        }
    }

    #[tokio::test]
    async fn second_adjustment_layer_preserves_hdr_highlight_separation() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 2, 1);
        stack.add_adjustment_layer(vec![AdjustmentOp::Tone {
            exposure: -2.0,
            contrast: 0.0,
            blacks: 0.0,
            whites: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            gamma: 1.0,
        }]);
        stack.add_adjustment_layer(Vec::new());

        let mut image_sources = HashMap::new();
        image_sources.insert(
            1,
            FloatImage {
                width: 2,
                height: 1,
                pixels: vec![2.0, 0.0, 0.0, 1.0, 4.0, 0.0, 0.0, 1.0].into(),
            },
        );

        let texture = renderer
            .render_stack_preview_texture(&stack, &image_sources, 2, 1, 2, 1, None)
            .expect("render stack preview texture");
        let pixels = renderer
            .readback_work_texture_to_f32(&texture, 2, 1)
            .await
            .expect("read back preview texture");

        let left = pixels[0];
        let right = pixels[4];

        assert!(
            left < right,
            "expected second adjustment layer to preserve highlight ordering, got left={left}, right={right}"
        );
        assert!(
            right > 0.9,
            "expected brighter highlight to stay above SDR white after two adjustment layers, got {right}"
        );
    }

    #[tokio::test]
    async fn masked_adjustment_only_affects_unmasked_pixels() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let make_sources = || {
            let mut image_sources = HashMap::new();
            image_sources.insert(
                1,
                FloatImage {
                    width: 1,
                    height: 2,
                    pixels: vec![0.25, 0.25, 0.25, 1.0, 0.25, 0.25, 0.25, 1.0].into(),
                },
            );
            image_sources
        };

        let baseline_stack = {
            let mut stack = LayerStack::new();
            stack.add_image_layer(1, 1, 2);
            stack
        };
        let unmasked_stack = {
            let mut stack = LayerStack::new();
            stack.add_image_layer(1, 1, 2);
            stack.add_adjustment_layer(vec![AdjustmentOp::Tone {
                exposure: 2.0,
                contrast: 0.0,
                blacks: 0.0,
                whites: 0.0,
                highlights: 0.0,
                shadows: 0.0,
                gamma: 1.0,
            }]);
            stack
        };
        let masked_stack = {
            let mut stack = unmasked_stack.clone();
            stack.set_mask(
                1,
                MaskData {
                    width: 1,
                    height: 2,
                    pixels: vec![0, 255].into(),
                },
            );
            stack
        };

        let baseline_tex = renderer
            .render_stack_preview_texture(
                &baseline_stack,
                &make_sources(),
                1,
                2,
                1,
                2,
                None,
            )
            .expect("baseline render");
        let baseline = renderer
            .readback_work_texture_to_f32(&baseline_tex, 1, 2)
            .await
            .expect("baseline readback");

        let unmasked_tex = renderer
            .render_stack_preview_texture(
                &unmasked_stack,
                &make_sources(),
                1,
                2,
                1,
                2,
                None,
            )
            .expect("unmasked render");
        let unmasked = renderer
            .readback_work_texture_to_f32(&unmasked_tex, 1, 2)
            .await
            .expect("unmasked readback");

        let masked_tex = renderer
            .render_stack_preview_texture(
                &masked_stack,
                &make_sources(),
                1,
                2,
                1,
                2,
                None,
            )
            .expect("masked render");
        let masked = renderer
            .readback_work_texture_to_f32(&masked_tex, 1, 2)
            .await
            .expect("masked readback");

        let top_baseline = baseline[0];
        let top_unmasked = unmasked[0];
        let top_masked = masked[0];
        let bottom_baseline = baseline[4];
        let bottom_unmasked = unmasked[4];
        let bottom_masked = masked[4];

        assert!(
            (top_masked - top_baseline).abs() < (top_unmasked - top_baseline).abs() * 0.25,
            "top pixel should stay near baseline when mask is zero: baseline={top_baseline}, masked={top_masked}, unmasked={top_unmasked}"
        );
        assert!(
            (bottom_masked - bottom_unmasked).abs() < (bottom_unmasked - bottom_baseline).abs() * 0.25,
            "bottom pixel should stay near unmasked result when mask is one: baseline={bottom_baseline}, masked={bottom_masked}, unmasked={bottom_unmasked}"
        );
    }

    #[tokio::test]
    async fn preview_crop_extracts_only_the_requested_region() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 4, 2);

        let mut image_sources = HashMap::new();
        image_sources.insert(
            1,
            FloatImage {
                width: 4,
                height: 2,
                pixels: vec![
                    10.0, 0.0, 0.0, 1.0, 20.0, 0.0, 0.0, 1.0, 30.0, 0.0, 0.0, 1.0, 40.0,
                    0.0, 0.0, 1.0, 50.0, 0.0, 0.0, 1.0, 60.0, 0.0, 0.0, 1.0, 70.0, 0.0,
                    0.0, 1.0, 80.0, 0.0, 0.0, 1.0,
                ]
                .into(),
            },
        );

        let texture = renderer
            .render_stack_preview_texture(
                &stack,
                &image_sources,
                4,
                2,
                2,
                2,
                Some(PreviewCrop {
                    x: 2.0,
                    y: 0.0,
                    width: 2.0,
                    height: 2.0,
                }),
            )
            .expect("render stack preview texture");
        let pixels = renderer
            .readback_work_texture_to_f32(&texture, 2, 2)
            .await
            .expect("read back preview texture");

        assert_eq!(
            pixels,
            vec![
                30.0, 0.0, 0.0, 1.0, 40.0, 0.0, 0.0, 1.0, 70.0, 0.0, 0.0, 1.0, 80.0, 0.0,
                0.0, 1.0,
            ]
        );
    }

    /// Build a 4×4 image where each pixel's R channel encodes its (col, row) as
    /// `R = row * 4 + col + 1` (values 1..16). G=B=0, A=1.
    fn make_4x4_source() -> (LayerStack, HashMap<TextureId, FloatImage>) {
        let mut pixels = Vec::with_capacity(4 * 4 * 4);
        for row in 0..4u32 {
            for col in 0..4u32 {
                pixels.push((row * 4 + col + 1) as f32); // R
                pixels.push(0.0); // G
                pixels.push(0.0); // B
                pixels.push(1.0); // A
            }
        }
        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 4, 4);
        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 4,
                height: 4,
                pixels: pixels.into(),
            },
        );
        (stack, sources)
    }

    fn r_channels(pixels: &[f32]) -> Vec<f32> {
        pixels.chunks(4).map(|px| px[0]).collect()
    }

    /// Crop layer at full resolution: target=canvas=4×4, crop to right half.
    /// Source R channel:  1  2  3  4 / 5  6  7  8 / 9 10 11 12 / 13 14 15 16
    /// Crop x=2,y=0,w=2,h=4 → columns 2-3 stretched to 4 output columns.
    /// At the native crop resolution (2×4 target) the crop is 1:1 with source pixels.
    #[tokio::test]
    async fn crop_layer_full_resolution() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };
        let (mut stack, sources) = make_4x4_source();
        stack.set_frame(Frame {
            x: 2.0,
            y: 0.0,
            width: 2.0,
            height: 4.0,
        });

        // Render at the crop's native resolution: 2×4 target for a 2×4 crop.
        let texture = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                4,
                4,
                2,
                4,
                Some(PreviewCrop {
                    x: 2.0,
                    y: 0.0,
                    width: 2.0,
                    height: 4.0,
                }),
            )
            .expect("render");
        let pixels = renderer
            .readback_work_texture_to_f32(&texture, 2, 4)
            .await
            .expect("readback");
        let r = r_channels(&pixels);

        // Expect source columns 2-3: [3,4, 7,8, 11,12, 15,16].
        let expected = [3.0, 4.0, 7.0, 8.0, 11.0, 12.0, 15.0, 16.0];
        for (i, (got, want)) in r.iter().zip(expected.iter()).enumerate() {
            let diff = (got - want).abs();
            assert!(diff < 0.6, "pixel {i}: expected {want}, got {got}");
        }
    }

    /// Crop applied at preview resolution (downscaled target) must sample from the
    /// correct region of the original canvas, producing the same visual result as the
    /// full-res render (just at lower resolution).
    #[tokio::test]
    async fn crop_layer_at_preview_resolution_matches_full_res() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };
        let (mut stack, sources) = make_4x4_source();
        stack.set_frame(Frame {
            x: 2.0,
            y: 0.0,
            width: 2.0,
            height: 4.0,
        });

        // Preview: canvas=4×4, target=2×2 (half res).
        let texture = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                4,
                4,
                2,
                2,
                Some(PreviewCrop {
                    x: 2.0,
                    y: 0.0,
                    width: 2.0,
                    height: 4.0,
                }),
            )
            .expect("render");
        let pixels = renderer
            .readback_work_texture_to_f32(&texture, 2, 2)
            .await
            .expect("readback");
        let r = r_channels(&pixels);

        // The 2×2 preview of the crop (cols 2-3, rows 0-3) should show:
        // top-left ≈ avg of source pixels {3,4,7,8} = 5.5
        // top-right ≈ same column range, still within [3,8]
        // All values must come from the right half (cols 2-3).
        for (i, val) in r.iter().enumerate() {
            assert!(
                *val >= 3.0 - 0.01 && *val <= 16.0 + 0.01,
                "pixel {i}: expected R from crop region (>=3), got {val}"
            );
        }
        // More specifically, top row values should be < bottom row values.
        assert!(
            r[0] < r[2] && r[1] < r[3],
            "top row should be dimmer than bottom: top={:?}, bottom={:?}",
            &r[..2],
            &r[2..]
        );
    }

    /// A frame of None must render identically to a frame covering the full canvas.
    #[tokio::test]
    async fn frame_none_matches_full_canvas_frame() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let (stack_none, sources) = make_4x4_source();
        let tex_none = renderer
            .render_stack_preview_texture(&stack_none, &sources, 4, 4, 4, 4, None)
            .expect("render none");
        let px_none = renderer
            .readback_work_texture_to_f32(&tex_none, 4, 4)
            .await
            .expect("readback");
        let r_none = r_channels(&px_none);

        let (mut stack_frame, _) = make_4x4_source();
        stack_frame.set_frame(Frame {
            x: 0.0,
            y: 0.0,
            width: 4.0,
            height: 4.0,
        });
        let tex_frame = renderer
            .render_stack_preview_texture(&stack_frame, &sources, 4, 4, 4, 4, None)
            .expect("render full frame");
        let px_frame = renderer
            .readback_work_texture_to_f32(&tex_frame, 4, 4)
            .await
            .expect("readback");
        let r_frame = r_channels(&px_frame);

        assert_eq!(
            r_none, r_frame,
            "frame None must match full-canvas frame:\nnone={r_none:?}\nframe={r_frame:?}"
        );
    }

    /// An expanded frame (larger than the canvas) must produce transparent margins
    /// outside the original source region while keeping interior pixels opaque.
    #[tokio::test]
    async fn expanded_frame_produces_transparent_margins() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let (mut stack, sources) = make_4x4_source();
        stack.set_frame(Frame {
            x: -2.0,
            y: -2.0,
            width: 8.0,
            height: 8.0,
        });

        let texture = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                4,
                4,
                8,
                8,
                Some(PreviewCrop {
                    x: -2.0,
                    y: -2.0,
                    width: 8.0,
                    height: 8.0,
                }),
            )
            .expect("render");
        let pixels = renderer
            .readback_work_texture_to_f32(&texture, 8, 8)
            .await
            .expect("readback");

        // Top-left corner (output pixel 0) maps to canvas (-2,-2): outside the source.
        let corner_alpha = pixels[3];
        assert!(
            corner_alpha < 0.05,
            "top-left margin should be transparent, got alpha={corner_alpha}"
        );

        // Center output pixel maps inside the original 0..4 source region.
        let center_idx = (4 * 8 + 4) * 4;
        let center_alpha = pixels[center_idx + 3];
        assert!(
            center_alpha > 0.95,
            "interior pixel should be opaque, got alpha={center_alpha}"
        );
    }

    fn set_image_transform(
        stack: &mut LayerStack,
        tx: f32,
        ty: f32,
        sx: f32,
        sy: f32,
        rot: f32,
    ) {
        if let shade_lib::Layer::Image { transform, .. } = &mut stack.layers[0].layer {
            transform.tx = tx;
            transform.ty = ty;
            transform.scale_x = sx;
            transform.scale_y = sy;
            transform.rotation = rot;
        } else {
            panic!("layer 0 is not an image layer");
        }
    }

    /// Translating an image layer shifts its content; the area it vacates
    /// becomes transparent.
    #[tokio::test]
    async fn image_transform_translation_shifts_content() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };
        let (mut stack, sources) = make_4x4_source();
        // Shift the image right by 2 source pixels.
        set_image_transform(&mut stack, 2.0, 0.0, 1.0, 1.0, 0.0);

        let texture = renderer
            .render_stack_preview_texture(&stack, &sources, 4, 4, 4, 4, None)
            .expect("render");
        let pixels = renderer
            .readback_work_texture_to_f32(&texture, 4, 4)
            .await
            .expect("readback");

        // Left two columns are vacated → transparent; right two columns opaque.
        for row in 0..4 {
            let left = pixels[(row * 4 + 0) * 4 + 3];
            let right = pixels[(row * 4 + 3) * 4 + 3];
            assert!(left < 0.05, "left column should be transparent, got {left}");
            assert!(right > 0.95, "right column should be opaque, got {right}");
        }
    }

    /// Scaling an image layer below 1× leaves a transparent margin inside the
    /// frame around the shrunken content.
    #[tokio::test]
    async fn image_transform_scale_leaves_transparent_margin() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };
        let (mut stack, sources) = make_4x4_source();
        // Shrink to half size about the image center.
        set_image_transform(&mut stack, 0.0, 0.0, 0.5, 0.5, 0.0);

        let texture = renderer
            .render_stack_preview_texture(&stack, &sources, 4, 4, 4, 4, None)
            .expect("render");
        let pixels = renderer
            .readback_work_texture_to_f32(&texture, 4, 4)
            .await
            .expect("readback");

        // Corner is outside the half-scaled image → transparent.
        let corner = pixels[3];
        assert!(corner < 0.05, "corner should be transparent, got {corner}");
        // The central pixels remain covered by the shrunken image.
        let center = pixels[(1 * 4 + 1) * 4 + 3];
        assert!(center > 0.95, "center should be opaque, got {center}");
    }

    #[tokio::test]
    async fn glow_preview_matches_downscaled_full_res_render() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut pixels = vec![0.0; 8 * 8 * 4];
        for row in 0..8usize {
            for col in 0..8usize {
                let base = (row * 8 + col) * 4;
                pixels[base + 3] = 1.0;
            }
        }
        let hot = (4 * 8 + 4) * 4;
        pixels[hot] = 10.0;
        pixels[hot + 1] = 3.0;
        pixels[hot + 2] = 1.0;

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 8, 8);
        stack.add_adjustment_layer(vec![AdjustmentOp::Glow(GlowParams {
            amount: 1.0,
            _pad: [0.0; 3],
        })]);

        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 8,
                height: 8,
                pixels: pixels.into(),
            },
        );

        let tex_full = renderer
            .render_stack_preview_texture(&stack, &sources, 8, 8, 8, 8, None)
            .expect("full-res render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 8, 8)
            .await
            .expect("readback");

        let tex_preview = renderer
            .render_stack_preview_texture(&stack, &sources, 8, 8, 4, 4, None)
            .expect("preview render");
        let px_preview = renderer
            .readback_work_texture_to_f32(&tex_preview, 4, 4)
            .await
            .expect("readback");

        let mut downscaled_full = Vec::with_capacity(4 * 4 * 4);
        for row in 0..4usize {
            for col in 0..4usize {
                for channel in 0..4usize {
                    let tl = px_full[((row * 2) * 8 + col * 2) * 4 + channel];
                    let tr = px_full[((row * 2) * 8 + col * 2 + 1) * 4 + channel];
                    let bl = px_full[((row * 2 + 1) * 8 + col * 2) * 4 + channel];
                    let br = px_full[((row * 2 + 1) * 8 + col * 2 + 1) * 4 + channel];
                    downscaled_full.push((tl + tr + bl + br) * 0.25);
                }
            }
        }

        for (i, (preview, full)) in
            px_preview.iter().zip(downscaled_full.iter()).enumerate()
        {
            let diff = (preview - full).abs();
            assert!(
                diff < 0.08,
                "channel {i}: preview={preview}, downscaled_full={full}, diff={diff}"
            );
        }
    }

    #[tokio::test]
    async fn tone_then_glow_preview_matches_downscaled_full_res_render() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut pixels = vec![0.0; 8 * 8 * 4];
        for row in 0..8usize {
            for col in 0..8usize {
                let base = (row * 8 + col) * 4;
                pixels[base] = 0.12;
                pixels[base + 1] = 0.08;
                pixels[base + 2] = 0.05;
                pixels[base + 3] = 1.0;
            }
        }
        let hot = (4 * 8 + 4) * 4;
        pixels[hot] = 0.9;
        pixels[hot + 1] = 0.75;
        pixels[hot + 2] = 0.6;

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 8, 8);
        stack.add_adjustment_layer(vec![
            AdjustmentOp::Tone {
                exposure: 1.3,
                contrast: 0.2,
                blacks: 0.0,
                whites: 0.0,
                highlights: 0.0,
                shadows: 0.0,
                gamma: 1.0,
            },
            AdjustmentOp::Glow(GlowParams {
                amount: 1.0,
                _pad: [0.0; 3],
            }),
        ]);

        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 8,
                height: 8,
                pixels: pixels.into(),
            },
        );

        let tex_full = renderer
            .render_stack_preview_texture(&stack, &sources, 8, 8, 8, 8, None)
            .expect("full-res render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 8, 8)
            .await
            .expect("readback");

        let tex_preview = renderer
            .render_stack_preview_texture(&stack, &sources, 8, 8, 4, 4, None)
            .expect("preview render");
        let px_preview = renderer
            .readback_work_texture_to_f32(&tex_preview, 4, 4)
            .await
            .expect("readback");

        let mut downscaled_full = Vec::with_capacity(4 * 4 * 4);
        for row in 0..4usize {
            for col in 0..4usize {
                for channel in 0..4usize {
                    let tl = px_full[((row * 2) * 8 + col * 2) * 4 + channel];
                    let tr = px_full[((row * 2) * 8 + col * 2 + 1) * 4 + channel];
                    let bl = px_full[((row * 2 + 1) * 8 + col * 2) * 4 + channel];
                    let br = px_full[((row * 2 + 1) * 8 + col * 2 + 1) * 4 + channel];
                    downscaled_full.push((tl + tr + bl + br) * 0.25);
                }
            }
        }

        for (i, (preview, full)) in
            px_preview.iter().zip(downscaled_full.iter()).enumerate()
        {
            let diff = (preview - full).abs();
            assert!(
                diff < 0.08,
                "channel {i}: preview={preview}, downscaled_full={full}, diff={diff}"
            );
        }
    }

    #[tokio::test]
    async fn cropped_glow_preview_matches_downscaled_zoomed_render() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut pixels = vec![0.0; 16 * 16 * 4];
        for row in 0..16usize {
            for col in 0..16usize {
                let base = (row * 16 + col) * 4;
                pixels[base] = 0.1;
                pixels[base + 1] = 0.08;
                pixels[base + 2] = 0.06;
                pixels[base + 3] = 1.0;
            }
        }
        for &(row, col, r, g, b) in &[
            (7usize, 9usize, 8.0, 2.5, 0.8),
            (8usize, 10usize, 5.0, 1.7, 0.5),
            (6usize, 8usize, 3.0, 1.2, 0.4),
        ] {
            let base = (row * 16 + col) * 4;
            pixels[base] = r;
            pixels[base + 1] = g;
            pixels[base + 2] = b;
        }

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 16, 16);
        stack.add_adjustment_layer(vec![AdjustmentOp::Glow(GlowParams {
            amount: 1.0,
            _pad: [0.0; 3],
        })]);

        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 16,
                height: 16,
                pixels: pixels.into(),
            },
        );

        let crop = PreviewCrop {
            x: 4.0,
            y: 3.0,
            width: 8.0,
            height: 6.0,
        };

        let tex_full = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                16,
                16,
                8,
                6,
                Some(crop.clone()),
            )
            .expect("full cropped render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 8, 6)
            .await
            .expect("readback");

        let tex_preview = renderer
            .render_stack_preview_texture(&stack, &sources, 16, 16, 4, 3, Some(crop))
            .expect("preview cropped render");
        let px_preview = renderer
            .readback_work_texture_to_f32(&tex_preview, 4, 3)
            .await
            .expect("readback");

        let mut downscaled_full = Vec::with_capacity(4 * 3 * 4);
        for row in 0..3usize {
            for col in 0..4usize {
                for channel in 0..4usize {
                    let tl = px_full[((row * 2) * 8 + col * 2) * 4 + channel];
                    let tr = px_full[((row * 2) * 8 + col * 2 + 1) * 4 + channel];
                    let bl = px_full[((row * 2 + 1) * 8 + col * 2) * 4 + channel];
                    let br = px_full[((row * 2 + 1) * 8 + col * 2 + 1) * 4 + channel];
                    downscaled_full.push((tl + tr + bl + br) * 0.25);
                }
            }
        }

        for (i, (preview, full)) in
            px_preview.iter().zip(downscaled_full.iter()).enumerate()
        {
            let diff = (preview - full).abs();
            assert!(
                diff < 0.08,
                "channel {i}: preview={preview}, downscaled_full={full}, diff={diff}"
            );
        }
    }

    #[tokio::test]
    async fn cropped_sharpen_preview_matches_downscaled_zoomed_render() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut pixels = vec![0.0; 16 * 16 * 4];
        for row in 0..16usize {
            for col in 0..16usize {
                let base = (row * 16 + col) * 4;
                let checker = if (row + col) % 2 == 0 { 0.18 } else { 0.72 };
                pixels[base] = checker;
                pixels[base + 1] = checker * 0.95;
                pixels[base + 2] = checker * 0.9;
                pixels[base + 3] = 1.0;
            }
        }

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 16, 16);
        stack.add_adjustment_layer(vec![AdjustmentOp::Sharpen(
            shade_lib::SharpenParams {
                amount: 1.0,
                threshold: 0.0,
            },
        )]);

        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 16,
                height: 16,
                pixels: pixels.into(),
            },
        );

        let crop = PreviewCrop {
            x: 4.0,
            y: 3.0,
            width: 8.0,
            height: 6.0,
        };

        let tex_full = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                16,
                16,
                8,
                6,
                Some(crop.clone()),
            )
            .expect("full cropped render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 8, 6)
            .await
            .expect("readback");

        let tex_preview = renderer
            .render_stack_preview_texture(&stack, &sources, 16, 16, 4, 3, Some(crop))
            .expect("preview cropped render");
        let px_preview = renderer
            .readback_work_texture_to_f32(&tex_preview, 4, 3)
            .await
            .expect("readback");

        let mut downscaled_full = Vec::with_capacity(4 * 3 * 4);
        for row in 0..3usize {
            for col in 0..4usize {
                for channel in 0..4usize {
                    let tl = px_full[((row * 2) * 8 + col * 2) * 4 + channel];
                    let tr = px_full[((row * 2) * 8 + col * 2 + 1) * 4 + channel];
                    let bl = px_full[((row * 2 + 1) * 8 + col * 2) * 4 + channel];
                    let br = px_full[((row * 2 + 1) * 8 + col * 2 + 1) * 4 + channel];
                    downscaled_full.push((tl + tr + bl + br) * 0.25);
                }
            }
        }

        for (i, (preview, full)) in
            px_preview.iter().zip(downscaled_full.iter()).enumerate()
        {
            let diff = (preview - full).abs();
            assert!(
                diff < 0.08,
                "channel {i}: preview={preview}, downscaled_full={full}, diff={diff}"
            );
        }
    }

    #[tokio::test]
    async fn cropped_vignette_preview_matches_full_res_subregion() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut pixels = vec![0.0; 16 * 16 * 4];
        for row in 0..16usize {
            for col in 0..16usize {
                let base = (row * 16 + col) * 4;
                pixels[base] = 1.0;
                pixels[base + 1] = 1.0;
                pixels[base + 2] = 1.0;
                pixels[base + 3] = 1.0;
            }
        }

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 16, 16);
        stack.set_frame(Frame {
            x: 4.0,
            y: 3.0,
            width: 8.0,
            height: 6.0,
        });
        stack.add_adjustment_layer(vec![AdjustmentOp::Vignette(VignetteParams {
            amount: 1.0,
            midpoint: 0.25,
            feather: 0.2,
            roundness: 1.0,
        })]);

        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 16,
                height: 16,
                pixels: pixels.into(),
            },
        );

        let tex_full = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                16,
                16,
                8,
                6,
                Some(PreviewCrop {
                    x: 4.0,
                    y: 3.0,
                    width: 8.0,
                    height: 6.0,
                }),
            )
            .expect("full cropped render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 8, 6)
            .await
            .expect("readback");

        let tex_preview = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                16,
                16,
                4,
                3,
                Some(PreviewCrop {
                    x: 5.0,
                    y: 4.0,
                    width: 4.0,
                    height: 3.0,
                }),
            )
            .expect("preview cropped render");
        let px_preview = renderer
            .readback_work_texture_to_f32(&tex_preview, 4, 3)
            .await
            .expect("readback");

        let mut full_subregion = Vec::with_capacity(4 * 3 * 4);
        for row in 0..3usize {
            for col in 0..4usize {
                let full_row = row + 1;
                let full_col = col + 1;
                let base = (full_row * 8 + full_col) * 4;
                full_subregion.extend_from_slice(&px_full[base..base + 4]);
            }
        }

        for (i, (preview, full)) in
            px_preview.iter().zip(full_subregion.iter()).enumerate()
        {
            let diff = (preview - full).abs();
            assert!(
                diff < 0.08,
                "channel {i}: preview={preview}, full_subregion={full}, diff={diff}"
            );
        }
    }

    #[tokio::test]
    async fn cropped_viewport_preview_matches_subregion_after_axis_aligned_crop() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut pixels = Vec::with_capacity(8 * 8 * 4);
        for row in 0..8u32 {
            for col in 0..8u32 {
                pixels.push((row * 8 + col + 1) as f32);
                pixels.push(0.0);
                pixels.push(0.0);
                pixels.push(1.0);
            }
        }

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 8, 8);
        stack.set_frame(Frame {
            x: 2.0,
            y: 2.0,
            width: 4.0,
            height: 4.0,
        });

        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 8,
                height: 8,
                pixels: pixels.into(),
            },
        );

        let tex_full = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                8,
                8,
                4,
                4,
                Some(PreviewCrop {
                    x: 2.0,
                    y: 2.0,
                    width: 4.0,
                    height: 4.0,
                }),
            )
            .expect("full cropped render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 4, 4)
            .await
            .expect("readback");

        let tex_preview = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                8,
                8,
                2,
                2,
                Some(PreviewCrop {
                    x: 3.0,
                    y: 3.0,
                    width: 2.0,
                    height: 2.0,
                }),
            )
            .expect("cropped viewport render");
        let px_preview = renderer
            .readback_work_texture_to_f32(&tex_preview, 2, 2)
            .await
            .expect("readback");

        let mut expected_subregion = Vec::with_capacity(2 * 2 * 4);
        for row in 0..2usize {
            for col in 0..2usize {
                let full_row = row + 1;
                let full_col = col + 1;
                let base = (full_row * 4 + full_col) * 4;
                expected_subregion.extend_from_slice(&px_full[base..base + 4]);
            }
        }

        for (i, (preview, expected)) in
            px_preview.iter().zip(expected_subregion.iter()).enumerate()
        {
            let diff = (preview - expected).abs();
            assert!(
                diff < 0.01,
                "channel {i}: preview={preview}, expected_subregion={expected}, diff={diff}"
            );
        }
    }

    #[tokio::test]
    async fn cropped_denoise_preview_matches_downscaled_zoomed_render() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let mut pixels = vec![0.0; 16 * 16 * 4];
        for row in 0..16usize {
            for col in 0..16usize {
                let base = (row * 16 + col) * 4;
                let signal: f32 = if (row + col) % 3 == 0 { 0.75 } else { 0.25 };
                let noise: f32 = if (row * 17 + col * 31) % 5 == 0 {
                    0.18
                } else {
                    -0.12
                };
                pixels[base] = (signal + noise).clamp(0.0, 1.0);
                pixels[base + 1] = (signal * 0.9 - noise * 0.5).clamp(0.0, 1.0);
                pixels[base + 2] = (signal * 0.8 + noise * 0.3).clamp(0.0, 1.0);
                pixels[base + 3] = 1.0;
            }
        }

        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 16, 16);
        stack.add_adjustment_layer(vec![AdjustmentOp::Denoise(
            shade_lib::DenoiseParams {
                luma_strength: 0.8,
                chroma_strength: 0.6,
                mode: 0,
                _pad: 0.0,
            },
        )]);

        let mut sources = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 16,
                height: 16,
                pixels: pixels.into(),
            },
        );

        let crop = PreviewCrop {
            x: 4.0,
            y: 3.0,
            width: 8.0,
            height: 6.0,
        };

        let tex_full = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                16,
                16,
                8,
                6,
                Some(crop.clone()),
            )
            .expect("full cropped render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 8, 6)
            .await
            .expect("readback");

        let tex_preview = renderer
            .render_stack_preview_texture(&stack, &sources, 16, 16, 4, 3, Some(crop))
            .expect("preview cropped render");
        let px_preview = renderer
            .readback_work_texture_to_f32(&tex_preview, 4, 3)
            .await
            .expect("readback");

        let mut downscaled_full = Vec::with_capacity(4 * 3 * 4);
        for row in 0..3usize {
            for col in 0..4usize {
                for channel in 0..4usize {
                    let tl = px_full[((row * 2) * 8 + col * 2) * 4 + channel];
                    let tr = px_full[((row * 2) * 8 + col * 2 + 1) * 4 + channel];
                    let bl = px_full[((row * 2 + 1) * 8 + col * 2) * 4 + channel];
                    let br = px_full[((row * 2 + 1) * 8 + col * 2 + 1) * 4 + channel];
                    downscaled_full.push((tl + tr + bl + br) * 0.25);
                }
            }
        }

        for (i, (preview, full)) in
            px_preview.iter().zip(downscaled_full.iter()).enumerate()
        {
            let diff = (preview - full).abs();
            assert!(
                diff < 0.1,
                "channel {i}: preview={preview}, downscaled_full={full}, diff={diff}"
            );
        }
    }

    /// Non-square canvas with crop: verifies that non-uniform preview scaling
    /// does not distort the crop region.
    #[tokio::test]
    async fn crop_on_non_square_canvas_preview_is_consistent() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        // 8×2 canvas (wide). Pixel R = col + 1.
        let mut pixels = Vec::with_capacity(8 * 2 * 4);
        for _row in 0..2u32 {
            for col in 0..8u32 {
                pixels.push((col + 1) as f32);
                pixels.push(0.0);
                pixels.push(0.0);
                pixels.push(1.0);
            }
        }
        let mut stack = LayerStack::new();
        stack.add_image_layer(1, 8, 2);
        // Crop to right half: x=4, y=0, w=4, h=2.
        stack.set_frame(Frame {
            x: 4.0,
            y: 0.0,
            width: 4.0,
            height: 2.0,
        });
        let mut sources: HashMap<TextureId, FloatImage> = HashMap::new();
        sources.insert(
            1,
            FloatImage {
                width: 8,
                height: 2,
                pixels: pixels.into(),
            },
        );

        // Full-res: target = 4×2 (native crop size).
        let tex_full = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                8,
                2,
                4,
                2,
                Some(PreviewCrop {
                    x: 4.0,
                    y: 0.0,
                    width: 4.0,
                    height: 2.0,
                }),
            )
            .expect("full render");
        let px_full = renderer
            .readback_work_texture_to_f32(&tex_full, 4, 2)
            .await
            .expect("readback");
        let r_full = r_channels(&px_full);

        // Preview: heavily downscaled to 2×2 (non-uniform: 4x horizontal, 1x vertical).
        let tex_small = renderer
            .render_stack_preview_texture(
                &stack,
                &sources,
                8,
                2,
                2,
                2,
                Some(PreviewCrop {
                    x: 4.0,
                    y: 0.0,
                    width: 4.0,
                    height: 2.0,
                }),
            )
            .expect("small render");
        let px_small = renderer
            .readback_work_texture_to_f32(&tex_small, 2, 2)
            .await
            .expect("readback");
        let r_small = r_channels(&px_small);

        // The crop region has cols 4-7 (R = 5,6,7,8).
        // Full-res 4×2: each pixel maps 1:1, so R values should be exactly 5,6,7,8 per row.
        for val in &r_full {
            assert!(
                *val >= 4.5 && *val <= 8.5,
                "full-res crop pixel R={val} outside expected range [5,8]"
            );
        }
        // Preview 2×2: should also only contain values from the crop region.
        for val in &r_small {
            assert!(
                *val >= 4.5 && *val <= 8.5,
                "preview crop pixel R={val} outside expected range [5,8]"
            );
        }
    }

    // ── Color pipeline correctness tests ─────────────────────────────────────

    /// The fast readback LUT must decode ACEScct before applying the sRGB OETF.
    /// Checks three anchor points and monotonicity across the visible range.
    #[test]
    fn acescct_display_lut_maps_key_luminances_to_correct_bytes() {
        use half::f16;
        let lut = acescct_to_srgb_u8_lut_from_f16();
        let lookup = |v: f32| lut[f16::from_f32(v).to_bits() as usize];

        // Linear 0 (ACEScct ≈ 0.073, the toe zero) → sRGB u8 0.
        assert_eq!(lookup(0.0), 0, "ACEScct 0.0 should map to u8 0");

        // ACEScct 0.4136 = 18% grey (linear 0.18) → sRGB ~0.461 → u8 ~118.
        let mid = lookup(0.4136);
        assert!(
            (mid as i32 - 118).abs() <= 3,
            "ACEScct midgrey (0.4136) → expected u8 ~118, got {mid}"
        );

        // ACEScct for linear 1.0 = (log2(1)+9.72)/17.52 ≈ 0.5548 → sRGB 1.0 → u8 255.
        let white_acescct = 9.72_f32 / 17.52; // ≈ 0.5548
        assert_eq!(
            lookup(white_acescct),
            255,
            "diffuse white (ACEScct {white_acescct:.4}) should be u8 255"
        );

        // Values well above diffuse white should still clip to 255.
        assert_eq!(lookup(0.80), 255, "over-white should clip to u8 255");

        // Monotonically non-decreasing through the normal display range.
        let mut prev = 0u8;
        for i in 0..=60 {
            let v = i as f32 * 0.01; // 0.00 … 0.60
            let byte = lookup(v);
            assert!(
                byte >= prev,
                "LUT dropped at v={v:.2}: {prev} → {byte} (must be non-decreasing)"
            );
            prev = byte;
        }
    }

    /// GPU color-transform pipeline converts linear sRGB neutral grey to ACEScct.
    /// Exercises mode 9 (linear → AP1 matrix → ACEScct OETF) in color_transform.wgsl.
    #[tokio::test]
    async fn color_transform_converts_linear_srgb_grey_to_acescct() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        // 18% grey: neutral channels are unchanged by any primary matrix, so
        // the output should be ACEScct(0.18) ≈ 0.4136.
        let input = vec![0.18_f32, 0.18, 0.18, 1.0];
        let in_tex = renderer.upload_float_texture(&input, 1, 1, "ct_grey_in");
        let out_tex = renderer.apply_color_transform(
            &in_tex,
            ColorTransformUniform::to_linear_srgb(&ColorSpace::LinearSrgb),
        );
        let pixels = renderer
            .readback_work_texture_to_f32(&out_tex, 1, 1)
            .await
            .expect("readback");

        let acescct = pixels[0];
        assert!(
            (acescct - 0.4136).abs() < 0.005,
            "linear sRGB 0.18 → ACEScct: expected ~0.4136, got {acescct:.4}"
        );
        // Neutral grey: all three channels must be equal.
        assert!(
            (pixels[0] - pixels[1]).abs() < 0.003,
            "R≠G after grey transform: {:?}",
            &pixels[..3]
        );
        assert!(
            (pixels[0] - pixels[2]).abs() < 0.003,
            "R≠B after grey transform: {:?}",
            &pixels[..3]
        );
    }

    /// Forward + inverse color-transform round-trips back to the original pixel value.
    /// Covers neutral greys (AP1 matrix is identity for neutral) and a chromatic value
    /// (exercises the full 3×3 matrix in both directions). Tests both linear sRGB and
    /// gamma-encoded sRGB paths.
    #[tokio::test]
    async fn color_transform_round_trips_for_linear_and_srgb_sources() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        let cases: &[(&str, ColorSpace, [f32; 4])] = &[
            (
                "linear grey 0.01",
                ColorSpace::LinearSrgb,
                [0.01, 0.01, 0.01, 1.0],
            ),
            (
                "linear grey 0.18",
                ColorSpace::LinearSrgb,
                [0.18, 0.18, 0.18, 1.0],
            ),
            (
                "linear grey 1.0",
                ColorSpace::LinearSrgb,
                [1.0, 1.0, 1.0, 1.0],
            ),
            // Chromatic pixel: exercises the full AP1 ↔ linear sRGB matrix paths.
            ("linear warm", ColorSpace::LinearSrgb, [0.8, 0.2, 0.05, 1.0]),
            // sRGB-encoded grey (mode 6 / mode 7 paths).
            ("sRGB grey 0.46", ColorSpace::Srgb, [0.46, 0.46, 0.46, 1.0]),
            ("sRGB warm", ColorSpace::Srgb, [0.8, 0.2, 0.05, 1.0]),
        ];

        for (label, cs, input) in cases {
            let in_tex = renderer.upload_float_texture(input, 1, 1, "rt_in");
            let fwd_tex = renderer.apply_color_transform(
                &in_tex,
                ColorTransformUniform::to_linear_srgb(cs),
            );
            let inv_tex = renderer.apply_color_transform(
                &fwd_tex,
                ColorTransformUniform::from_linear_srgb(cs),
            );
            let pixels = renderer
                .readback_work_texture_to_f32(&inv_tex, 1, 1)
                .await
                .expect("readback");

            for ch in 0..3usize {
                assert!(
                    (pixels[ch] - input[ch]).abs() < 0.01,
                    "{label} ch{ch}: round-trip expected {:.3}, got {:.4}",
                    input[ch],
                    pixels[ch]
                );
            }
        }
    }

    /// +1 EV exposure must shift ACEScct values by exactly 1/17.52 (the log step for one
    /// stop), which in linear space corresponds to a 2× luminance increase.
    /// Verified at shadow, midgrey, and highlight positions.
    #[tokio::test]
    async fn exposure_one_stop_doubles_linear_luminance() {
        let Some(renderer) = renderer_or_skip().await else {
            return;
        };

        // The shader's LOG_STEP constant: 1 EV = 1/17.52 in ACEScct units.
        let log_step = 1.0_f32 / 17.52;

        // Inline ACEScct→linear matching tone.wgsl / acescct_to_linear_f32.
        let decode = |v: f32| -> f32 { acescct_to_linear_f32(v) };

        // Shadow (0.25), midgrey (0.4136), highlight (0.52).
        for &acescct_in in &[0.25_f32, 0.4136, 0.52] {
            let input = vec![acescct_in, acescct_in, acescct_in, 1.0];
            let in_tex = renderer.upload_float_texture(&input, 1, 1, "exp_in");
            let out_tex = renderer
                .tone_pipeline
                .process(
                    &renderer.ctx,
                    &in_tex,
                    ToneParams {
                        exposure: 1.0,
                        gamma: 1.0,
                        ..Default::default()
                    },
                )
                .expect("tone pipeline");
            let pixels = renderer
                .readback_work_texture_to_f32(&out_tex, 1, 1)
                .await
                .expect("readback");

            let acescct_out = pixels[0];

            // 1. ACEScct shift equals log_step (tolerance accounts for f16 quantisation).
            assert!(
                (acescct_out - acescct_in - log_step).abs() < 0.005,
                "+1 EV @ ACEScct {acescct_in:.4}: expected shift {log_step:.4}, got {:.4}",
                acescct_out - acescct_in
            );

            // 2. Equivalent linear-space ratio ≈ 2.0 (±5 %).
            let ratio = decode(acescct_out) / decode(acescct_in);
            assert!(
                (ratio - 2.0).abs() < 0.10,
                "+1 EV @ ACEScct {acescct_in:.4}: linear ratio should be ~2.0, got {ratio:.3}"
            );
        }
    }
}

/// Round `value` up to the nearest multiple of `alignment`.
#[inline]
fn align_up(value: u32, alignment: u32) -> u32 {
    (value + alignment - 1) & !(alignment - 1)
}
