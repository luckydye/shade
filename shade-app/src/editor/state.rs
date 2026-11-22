use super::layers::{
    AdjustmentValues, ColorValues, CurvesValues, DenoiseValues, FrameValues, GlowValues,
    GrainValues, HslValues, ImageTransformValues, LayerEntryInfo, LayerStackInfo,
    LsCurveValues, MaskParamsInfo, SharpenValues, ToneValues, VignetteValues,
};
use super::text_layers::{
    text_align_str, text_anchor_str, TextBoundsValues, TextGlyphBox, TextLayerValues, TextLayoutValues,
    TextStyleValues,
    TextTransformValues,
};
use serde::{Deserialize, Serialize};
use shade_lib::{
    to_acescct_f32, AdjustmentOp, FloatImage, FontEntry, FontId, LayerStack,
};
use std::collections::HashMap;
use std::sync::Arc;

pub type ImageSources = Arc<HashMap<shade_lib::TextureId, FloatImage>>;

pub struct EditorState {
    pub stack: LayerStack,
    pub image_sources: ImageSources,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub next_texture_id: u64,
    pub source_bit_depth: String,
    pub current_image_hash: Option<String>,
    pub current_image_source: Option<String>,
    pub current_snapshot_id: Option<String>,
    pub next_open_request_id: u64,
    pub active_open_request_id: u64,
    pub history: super::history::History,
}
pub fn texture_id_for_fingerprint(
    fingerprint: &str,
) -> Result<shade_lib::TextureId, String> {
    let prefix = fingerprint
        .get(..16)
        .ok_or_else(|| format!("invalid file hash: {fingerprint}"))?;
    u64::from_str_radix(prefix, 16).map_err(|e| e.to_string())
}
/// Brush mask params carry their pixels only as of creation; sync the live
/// pixel data from the mask store so the params are self-contained.
pub fn synced_mask_params(
    stack: &LayerStack,
    id: shade_lib::MaskId,
) -> Option<shade_lib::MaskParams> {
    let params = stack.mask_params.get(&id)?;
    Some(match params {
        shade_lib::MaskParams::Brush { .. } => {
            let data = stack.masks.get(&id)?;
            shade_lib::MaskParams::Brush {
                width: data.width,
                height: data.height,
                pixels: data.encode_png(),
            }
        }
        _ => params.clone(),
    })
}
pub fn base_image_transform(stack: &LayerStack) -> Option<shade_lib::AffineTransform> {
    stack.layers.iter().find_map(|entry| match &entry.layer {
        shade_lib::Layer::Image {
            transform,
            asset: None,
            ..
        } => Some(transform.clone()),
        _ => None,
    })
}
pub fn set_base_image_transform(
    stack: &mut LayerStack,
    transform: shade_lib::AffineTransform,
) {
    for entry in stack.layers.iter_mut() {
        if let shade_lib::Layer::Image {
            transform: image_transform,
            asset: None,
            ..
        } = &mut entry.layer
        {
            *image_transform = transform;
            return;
        }
    }
}
/// The document's edits: every layer but the base image, which reloads from
/// its source. Added image layers stay; their pixels live in edit assets.
pub fn edit_layer_data(stack: &LayerStack) -> PersistedLayerData {
    let layers: Vec<_> = stack
        .layers
        .iter()
        .filter(|entry| !entry.layer.is_base_image())
        .cloned()
        .collect();
    // Persist the fonts referenced by the surviving text layers so reopened
    // documents can lay out their glyphs — without this, font_id N points at
    // an empty registry on load and the renderer errors out.
    let mut fonts: HashMap<FontId, FontEntry> = HashMap::new();
    for entry in &layers {
        if let shade_lib::Layer::Text { style, .. } = &entry.layer {
            if let Some(font) = stack.fonts.get(&style.font_id) {
                fonts.insert(style.font_id, font.clone());
            }
        }
    }
    let mask_params = layers
        .iter()
        .filter_map(|entry| entry.mask)
        .filter_map(|id| Some((id, synced_mask_params(stack, id)?)))
        .collect();
    PersistedLayerData {
        layers,
        mask_params,
        fonts,
        frame: stack.frame,
        background_color: stack.background_color,
        image_transform: base_image_transform(stack),
        mask_assets: HashMap::new(),
        font_assets: HashMap::new(),
    }
}
/// Drop added image layers (and their masks): presets carry looks, not
/// pictures, and must stay portable to other images and machines.
pub fn strip_asset_image_layers(
    layers: &mut Vec<shade_lib::LayerEntry>,
    mask_params: &mut HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
) {
    layers.retain(|entry| !matches!(entry.layer, shade_lib::Layer::Image { .. }));
    let used: std::collections::HashSet<_> =
        layers.iter().filter_map(|entry| entry.mask).collect();
    mask_params.retain(|id, _| used.contains(id));
}
/// Edit asset hashes of the added image layers in `layers`.
pub fn image_layer_assets(layers: &[shade_lib::LayerEntry]) -> Vec<(shade_lib::TextureId, String)> {
    layers
        .iter()
        .filter_map(|entry| match &entry.layer {
            shade_lib::Layer::Image {
                texture_id,
                asset: Some(asset),
                ..
            } => Some((*texture_id, asset.clone())),
            _ => None,
        })
        .collect()
}
pub fn ensure_no_base_image_layer(layers: &[shade_lib::LayerEntry]) -> Result<(), String> {
    if layers.iter().any(|entry| entry.layer.is_base_image()) {
        return Err("persisted edit versions cannot contain the base image layer".into());
    }
    Ok(())
}
/// Parse a persisted `layers_json` column.
///
/// @deprecated Bare `Vec<LayerEntry>` rows predate `PersistedLayerData` and are
/// still accepted so old databases keep loading.
pub fn parse_layer_data(json: &str) -> Result<PersistedLayerData, String> {
    let error = match serde_json::from_str::<PersistedLayerData>(json) {
        Ok(data) => return Ok(data),
        Err(error) => error,
    };
    if !json.trim_start().starts_with('[') {
        return Err(error.to_string());
    }
    let layers: Vec<shade_lib::LayerEntry> =
        serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(PersistedLayerData {
        layers,
        mask_params: HashMap::new(),
        fonts: HashMap::new(),
        frame: None,
        background_color: None,
        image_transform: None,
        mask_assets: HashMap::new(),
        font_assets: HashMap::new(),
    })
}
/// Rebuild the masks of `stack.layers[base_idx..]` from persisted params.
/// Returns one error per brush mask that cannot be decoded (e.g. one saved in
/// the old raw-pixel format); that layer gets an empty brush mask, so its
/// adjustment is hidden rather than applied to the whole image.
pub fn restore_masks_from_params(
    stack: &mut LayerStack,
    base_idx: usize,
    saved_params: &HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
    width: u32,
    height: u32,
) -> Vec<String> {
    let mut errors = Vec::new();
    for i in base_idx..stack.layers.len() {
        let Some(old_id) = stack.layers[i].mask else {
            continue;
        };
        let Some(params) = saved_params.get(&old_id) else {
            stack.layers[i].mask = None;
            continue;
        };
        let mask = match params {
            shade_lib::MaskParams::Linear { x1, y1, x2, y2 } => {
                let mut m = shade_lib::MaskData::new_empty(width, height);
                m.fill_linear_gradient(*x1, *y1, *x2, *y2);
                m
            }
            shade_lib::MaskParams::Radial { cx, cy, radius } => {
                let mut m = shade_lib::MaskData::new_empty(width, height);
                m.fill_radial_gradient(*cx, *cy, *radius);
                m
            }
            shade_lib::MaskParams::Brush {
                width: bw,
                height: bh,
                pixels,
            } => shade_lib::MaskData::decode_png(pixels, *bw, *bh).unwrap_or_else(|e| {
                errors.push(format!("layer {i}: brush mask could not be restored: {e}"));
                shade_lib::MaskData::new_empty(*bw, *bh)
            }),
            shade_lib::MaskParams::Subject {
                width: bw,
                height: bh,
                pixels,
            } => shade_lib::MaskData::decode_png(pixels, *bw, *bh).unwrap_or_else(|e| {
                errors.push(format!("layer {i}: subject mask could not be restored: {e}"));
                shade_lib::MaskData::new_empty(*bw, *bh)
            }),
        };
        stack.set_mask_with_params(i, mask, params.clone());
    }
    errors
}
/// Fail with the per-layer mask errors of [`restore_masks_from_params`]; called
/// once the rest of the document load is committed, so it surfaces loudly.
pub fn ensure_masks_restored(mask_errors: Vec<String>) -> Result<(), String> {
    if mask_errors.is_empty() {
        return Ok(());
    }
    Err(mask_errors.join("; "))
}
/// Re-register persisted fonts on the stack so text layers can lay out after
/// reload. `LayerStack::restore_fonts` migrates legacy ids onto deterministic
/// family/name ids and rewrites text references when needed.
pub fn restore_fonts_into_stack(
    stack: &mut LayerStack,
    fonts: &HashMap<FontId, FontEntry>,
) {
    stack.restore_fonts(fonts);
    // The bundled default font is registered lazily and isn't always serialized,
    // so a restored text layer can reference an id with no font behind it;
    // rewrite it to the default font so the layer renders instead of being skipped.
    stack.backfill_missing_text_fonts();
}
pub fn build_persisted_layer_stack(
    texture_id: shade_lib::TextureId,
    width: u32,
    height: u32,
    persisted: &PersistedEditVersion,
) -> Result<LayerStack, String> {
    ensure_no_base_image_layer(&persisted.data.layers)?;
    let mut stack = LayerStack::new();
    stack.add_image_layer(texture_id, width, height);
    let base_idx = stack.layers.len();
    stack.layers.extend(persisted.data.layers.clone());
    ensure_masks_restored(restore_masks_from_params(
        &mut stack,
        base_idx,
        &persisted.data.mask_params,
        width,
        height,
    ))?;
    restore_fonts_into_stack(&mut stack, &persisted.data.fonts);
    stack.frame = persisted.data.frame;
    stack.background_color = persisted.data.background_color;
    if let Some(transform) = &persisted.data.image_transform {
        set_base_image_transform(&mut stack, transform.clone());
    }
    stack.generation += 1;
    Ok(stack)
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PersistedLayerData {
    pub layers: Vec<shade_lib::LayerEntry>,
    #[serde(default)]
    pub mask_params: HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
    /// Fonts referenced by text layers, by their original FontId. Defaulted
    /// for back-compat with snapshots saved before text layers existed.
    #[serde(default)]
    pub fonts: HashMap<FontId, FontEntry>,
    /// Document output frame (crop / expanded canvas). The image layer is
    /// excluded from persisted layers, so the frame and the image transform are
    /// stored alongside and reapplied on load.
    #[serde(default)]
    pub frame: Option<shade_lib::Frame>,
    #[serde(default)]
    pub background_color: Option<[f32; 4]>,
    #[serde(default)]
    pub image_transform: Option<shade_lib::AffineTransform>,
    /// Stored rows only: brush/subject mask PNGs moved to edit assets, by mask
    /// id. Their `mask_params` pixels are empty until loaded back.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub mask_assets: HashMap<shade_lib::MaskId, String>,
    /// Stored rows only: uploaded font files moved to edit assets, by font id.
    /// Their `fonts` blobs are empty until loaded back.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub font_assets: HashMap<FontId, String>,
}
#[derive(Debug)]
pub struct PersistedEditVersion {
    pub id: String,
    pub data: PersistedLayerData,
    /// Decoded pixels of the added image layers, by texture id.
    pub images: HashMap<shade_lib::TextureId, FloatImage>,
    /// Edit assets that could not be loaded; the document opens without them.
    pub asset_errors: Vec<String>,
}
impl PersistedEditVersion {
    pub fn new(id: String, data: PersistedLayerData) -> Self {
        Self {
            id,
            data,
            images: HashMap::new(),
            asset_errors: Vec::new(),
        }
    }
}
/// Sources for rendering a persisted edit: the base image plus the added
/// image layers' pixels.
pub fn persisted_sources(
    base_texture_id: shade_lib::TextureId,
    base: FloatImage,
    persisted: Option<&PersistedEditVersion>,
) -> ImageSources {
    let mut sources = HashMap::from([(base_texture_id, base)]);
    if let Some(persisted) = persisted {
        sources.extend(persisted.images.iter().map(|(id, image)| (*id, image.clone())));
    }
    Arc::new(sources)
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct LayerInfoResponse {
    pub layer_count: usize,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub source_bit_depth: String,
    pub fingerprint: Option<String>,
}
impl Default for EditorState {
    fn default() -> Self {
        Self {
            stack: LayerStack::new(),
            image_sources: Arc::new(HashMap::new()),
            canvas_width: 1920,
            canvas_height: 1080,
            next_texture_id: 1,
            source_bit_depth: "Unknown".into(),
            current_image_hash: None,
            current_image_source: None,
            current_snapshot_id: None,
            next_open_request_id: 0,
            active_open_request_id: 0,
            history: super::history::History::default(),
        }
    }
}
impl EditorState {
    pub fn begin_open_request(&mut self) -> u64 {
        self.next_open_request_id += 1;
        self.active_open_request_id = self.next_open_request_id;
        self.active_open_request_id
    }

    pub fn is_current_open_request(&self, request_id: u64) -> bool {
        self.active_open_request_id == request_id
    }

    /// Replace the document with sRGB-encoded `pixels`, converted to ACEScct.
    pub fn replace_with_image(
        &mut self,
        mut pixels: Vec<f32>,
        width: u32,
        height: u32,
        source_bit_depth: String,
        color_space: shade_lib::ColorSpace,
    ) -> LayerInfoResponse {
        // Convert source pixels to ACEScct (the internal working space).
        to_acescct_f32(&mut pixels, &color_space);
        self.replace_with_linear_image(pixels, width, height, source_bit_depth)
    }

    /// Replace the document with pixels already in the working space.
    pub fn replace_with_linear_image(
        &mut self,
        pixels: Vec<f32>,
        width: u32,
        height: u32,
        source_bit_depth: String,
    ) -> LayerInfoResponse {
        self.replace_with_working_image(
            FloatImage {
                pixels: pixels.into(),
                width,
                height,
            },
            source_bit_depth,
        )
    }

    /// Replace the document with an image already in the working space.
    pub fn replace_with_working_image(
        &mut self,
        image: FloatImage,
        source_bit_depth: String,
    ) -> LayerInfoResponse {
        let (width, height) = (image.width, image.height);
        let texture_id = self.next_texture_id;
        self.next_texture_id += 1;
        // System fonts are host-registered (the web fetches its default font at
        // runtime), not document data: they survive opening another image.
        let system_fonts = std::mem::take(&mut self.stack.fonts)
            .into_iter()
            .filter(|(_, font)| font.system)
            .collect();
        self.stack = LayerStack::new();
        self.stack.fonts = system_fonts;
        self.image_sources = Arc::new(HashMap::from([(texture_id, image)]));
        self.canvas_width = width;
        self.canvas_height = height;
        self.source_bit_depth = source_bit_depth.clone();
        self.current_image_hash = None;
        self.current_image_source = None;
        self.current_snapshot_id = None;
        self.stack.add_image_layer(texture_id, width, height);
        self.stack.add_adjustment_layer(vec![AdjustmentOp::Tone {
            exposure: 0.0,
            contrast: 0.0,
            blacks: 0.0,
            whites: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            gamma: 1.0,
        }]);
        LayerInfoResponse {
            layer_count: self.stack.layers.len(),
            canvas_width: width,
            canvas_height: height,
            source_bit_depth,
            fingerprint: None,
        }
    }

    /// Make the pixels of added image layers available to rendering. Sources
    /// stay until another image opens, so undo can bring a removed layer back.
    pub fn add_image_sources(
        &mut self,
        sources: impl IntoIterator<Item = (shade_lib::TextureId, FloatImage)>,
    ) {
        Arc::make_mut(&mut self.image_sources).extend(sources);
    }

    /// Keep the base image layer and replace everything above it with
    /// `layers`, rebuilding their masks from `mask_params` at canvas size.
    /// Callers bump `stack.generation` after applying any further document
    /// fields. `Ok` holds the per-layer mask errors of [`restore_masks_from_params`].
    pub fn replace_non_image_layers(
        &mut self,
        layers: Vec<shade_lib::LayerEntry>,
        mask_params: &HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
        missing_image_error: &str,
    ) -> Result<Vec<String>, String> {
        let image_layers: Vec<_> = self
            .stack
            .layers
            .iter()
            .filter(|entry| entry.layer.is_base_image())
            .cloned()
            .collect();
        if image_layers.is_empty() {
            return Err(missing_image_error.into());
        }
        self.stack.layers = image_layers;
        self.stack.masks.clear();
        self.stack.mask_params.clear();
        let base_idx = self.stack.layers.len();
        self.stack.layers.extend(layers);
        let (w, h) = (self.canvas_width, self.canvas_height);
        Ok(restore_masks_from_params(&mut self.stack, base_idx, mask_params, w, h))
    }

    /// [`Self::replace_non_image_layers`] plus the layers' fonts; bumps the
    /// stack generation. Used for loading presets and snapshots.
    pub fn replace_edit_layers(
        &mut self,
        layers: Vec<shade_lib::LayerEntry>,
        mask_params: &HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
        fonts: &HashMap<FontId, FontEntry>,
        missing_image_error: &str,
    ) -> Result<Vec<String>, String> {
        let mask_errors =
            self.replace_non_image_layers(layers, mask_params, missing_image_error)?;
        restore_fonts_into_stack(&mut self.stack, fonts);
        self.stack.generation += 1;
        Ok(mask_errors)
    }

    pub fn restore_persisted_layers(
        &mut self,
        fingerprint: String,
        source_name: Option<String>,
        persisted: Option<PersistedEditVersion>,
    ) -> Result<Vec<String>, String> {
        self.current_image_hash = Some(fingerprint);
        self.current_image_source = source_name;
        self.current_snapshot_id = persisted.as_ref().map(|v| v.id.clone());
        let Some(persisted) = persisted else {
            return Ok(Vec::new());
        };
        self.replace_with_version(
            persisted,
            "cannot restore persisted edits without an image layer",
        )
    }

    /// [`Self::replace_document`] with a loaded edit version, including its
    /// added image layers' pixels. `Ok` holds mask and asset errors.
    pub fn replace_with_version(
        &mut self,
        persisted: PersistedEditVersion,
        missing_image_error: &str,
    ) -> Result<Vec<String>, String> {
        let mut errors = self.replace_document(persisted.data, missing_image_error)?;
        self.add_image_sources(persisted.images);
        errors.extend(persisted.asset_errors);
        Ok(errors)
    }

    /// Replace every part of the document but the base image (layers, masks,
    /// fonts, frame, background, image transform) with persisted edit data.
    /// Added image layers need their sources ([`Self::add_image_sources`]).
    /// `Ok` holds the per-layer mask errors of [`restore_masks_from_params`].
    pub fn replace_document(
        &mut self,
        data: PersistedLayerData,
        missing_image_error: &str,
    ) -> Result<Vec<String>, String> {
        ensure_no_base_image_layer(&data.layers)?;
        let mask_errors = self.replace_non_image_layers(
            data.layers,
            &data.mask_params,
            missing_image_error,
        )?;
        restore_fonts_into_stack(&mut self.stack, &data.fonts);
        self.stack.frame = data.frame;
        self.stack.background_color = data.background_color;
        if let Some(transform) = data.image_transform {
            set_base_image_transform(&mut self.stack, transform);
        }
        self.stack.generation += 1;
        Ok(mask_errors)
    }

    /// Clone what a render worker needs. Errors when no image is loaded.
    pub fn render_state(&self) -> Result<(LayerStack, ImageSources, u32, u32), String> {
        if self.canvas_width == 0 {
            return Err("no image loaded".to_string());
        }
        Ok((
            self.stack.clone(),
            self.image_sources.clone(),
            self.canvas_width,
            self.canvas_height,
        ))
    }

    pub fn layer_stack_info(&self) -> LayerStackInfo {
        // Build a single layout engine for all text layers in this snapshot pass.
        // cosmic-text/fontdb init dominates per-call cost (~ms), so amortizing it
        // matters when a document has several text layers.
        let has_text = self
            .stack
            .layers
            .iter()
            .any(|l| matches!(l.layer, shade_lib::Layer::Text { .. }));
        let mut layout_engine = if has_text {
            shade_lib::TextLayoutEngine::new(&self.stack.fonts).ok()
        } else {
            None
        };
        let layers = self
            .stack
            .layers
            .iter()
            .map(|l| LayerEntryInfo {
                kind: match &l.layer {
                    shade_lib::Layer::Image { .. } => "image".into(),
                    shade_lib::Layer::Adjustment { .. } => "adjustment".into(),
                    shade_lib::Layer::Text { .. } => "text".into(),
                    shade_lib::Layer::Group { .. } => "group".into(),
                },
                base: l.layer.is_base_image(),
                name: l.name.clone(),
                visible: l.visible,
                grouped: l.grouped,
                collapsed: matches!(l.layer, shade_lib::Layer::Group { collapsed: true }),
                opacity: l.opacity,
                blend_mode: format!("{:?}", l.blend_mode),
                has_mask: l.mask.is_some(),
                mask_inverted: l.mask_inverted,
                mask_params: l
                    .mask
                    .and_then(|id| self.stack.mask_params.get(&id))
                    .map(MaskParamsInfo::from),
                transform: match &l.layer {
                    shade_lib::Layer::Image {
                        transform,
                        texture_id,
                        ..
                    } => {
                        let source = self.image_sources.get(texture_id);
                        Some(ImageTransformValues {
                            tx: transform.tx,
                            ty: transform.ty,
                            scale_x: transform.scale_x,
                            scale_y: transform.scale_y,
                            rotation: transform.rotation,
                            source_width: source.map_or(0, |image| image.width),
                            source_height: source.map_or(0, |image| image.height),
                        })
                    }
                    _ => None,
                },
                text: match &l.layer {
                    shade_lib::Layer::Text {
                        content,
                        style,
                        transform,
                    } => {
                        let placed = layout_engine.as_mut().and_then(|e| e.layout(content, style).ok());
                        let bounds = placed
                            .as_deref()
                            .and_then(shade_lib::compute_text_aabb)
                            .map(|b| TextBoundsValues {
                                // Keep this as the translated, unrotated layout
                                // AABB. The viewport applies `transform.rotation`
                                // to this rect for hit-testing and selection chrome.
                                x: b.x + transform.tx,
                                y: b.y + transform.ty,
                                width: b.width,
                                height: b.height,
                            });
                        let layout = placed.zip(bounds).map(|(placed, b)| TextLayoutValues {
                            text: content.text.clone(),
                            glyphs: placed
                                .iter()
                                .map(|g| TextGlyphBox {
                                    start: g.text_start,
                                    end: g.text_end,
                                    x: g.x + transform.tx,
                                    width: g.advance,
                                    line_top: g.line_top + transform.ty,
                                    line_height: g.line_height,
                                })
                                .collect(),
                            empty_line_x: match style.align {
                                shade_lib::TextAlign::Left | shade_lib::TextAlign::Justify => b.x,
                                shade_lib::TextAlign::Center => b.x + b.width * 0.5,
                                shade_lib::TextAlign::Right => b.x + b.width,
                            },
                        });
                        Some(TextLayerValues {
                            content: content.text.clone(),
                            style: TextStyleValues {
                                font_id: style.font_id,
                                size_px: style.size_px,
                                line_height: style.line_height,
                                letter_spacing: style.letter_spacing,
                                max_width: style.max_width,
                                align: text_align_str(style.align).into(),
                                anchor: text_anchor_str(style.anchor).into(),
                                weight: style.weight,
                                italic: style.italic,
                                color: style.color,
                            },
                            transform: TextTransformValues {
                                tx: transform.tx,
                                ty: transform.ty,
                                scale_x: transform.scale_x,
                                scale_y: transform.scale_y,
                                rotation: transform.rotation,
                            },
                            bounds,
                            layout,
                        })
                    }
                    _ => None,
                },
                adjustments: match &l.layer {
                    shade_lib::Layer::Adjustment { ops } => Some(adjustment_values(ops)),
                    _ => None,
                },
            })
            .collect();
        LayerStackInfo {
            layers,
            canvas_width: self.canvas_width,
            canvas_height: self.canvas_height,
            frame: self.stack.frame.map(|f| FrameValues {
                x: f.x,
                y: f.y,
                width: f.width,
                height: f.height,
            }),
            background_color: self.stack.background_color,
            generation: self.stack.generation,
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
        }
    }
}
pub fn adjustment_values(ops: &[AdjustmentOp]) -> AdjustmentValues {
    let mut adjustments = AdjustmentValues::default();
    for op in ops {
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
                adjustments.tone = Some(ToneValues {
                    exposure: *exposure,
                    contrast: *contrast,
                    blacks: *blacks,
                    whites: *whites,
                    highlights: *highlights,
                    shadows: *shadows,
                    gamma: *gamma,
                });
            }
            AdjustmentOp::Color(params) => {
                adjustments.color = Some(ColorValues {
                    saturation: params.saturation,
                    vibrancy: params.vibrancy,
                    temperature: params.temperature,
                    tint: params.tint,
                    lift: params.lift,
                    gamma: params.gamma,
                    gain: params.gain,
                });
            }
            AdjustmentOp::Curves {
                lut_r,
                lut_g,
                lut_b,
                lut_master,
                per_channel,
                control_points,
            } => {
                adjustments.curves = Some(CurvesValues {
                    lut_r: lut_r.clone(),
                    lut_g: lut_g.clone(),
                    lut_b: lut_b.clone(),
                    lut_master: lut_master.clone(),
                    per_channel: *per_channel,
                    control_points: control_points.clone(),
                });
            }
            AdjustmentOp::LsCurve {
                lut,
                control_points,
            } => {
                adjustments.ls_curve = Some(LsCurveValues {
                    lut: lut.clone(),
                    control_points: control_points.clone(),
                });
            }
            AdjustmentOp::Vignette(params) => {
                adjustments.vignette = Some(VignetteValues {
                    amount: params.amount,
                });
            }
            AdjustmentOp::Sharpen(params) => {
                adjustments.sharpen = Some(SharpenValues {
                    amount: params.amount,
                });
            }
            AdjustmentOp::Grain(params) => {
                adjustments.grain = Some(GrainValues {
                    amount: params.amount,
                    size: params.size,
                });
            }
            AdjustmentOp::Glow(params) => {
                adjustments.glow = Some(GlowValues {
                    amount: params.amount,
                });
            }
            AdjustmentOp::Hsl(params) => {
                adjustments.hsl = Some(HslValues {
                    red_hue: params.red_hue,
                    red_sat: params.red_sat,
                    red_lum: params.red_lum,
                    green_hue: params.green_hue,
                    green_sat: params.green_sat,
                    green_lum: params.green_lum,
                    blue_hue: params.blue_hue,
                    blue_sat: params.blue_sat,
                    blue_lum: params.blue_lum,
                });
            }
            AdjustmentOp::Denoise(params) => {
                adjustments.denoise = Some(DenoiseValues {
                    luma_strength: params.luma_strength,
                    chroma_strength: params.chroma_strength,
                    mode: params.mode,
                });
            }
        }
    }
    adjustments
}
