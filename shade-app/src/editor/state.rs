use super::layers::{
    AdjustmentValues, FrameValues, ImageTransformValues, LayerEntryInfo, LayerStackInfo,
    MaskParamsInfo,
};
use super::text_layers::{
    text_align_str, text_anchor_str, TextBoundsValues, TextGlyphBox, TextLayerValues, TextLayoutValues,
    TextStyleValues,
    TextTransformValues,
};
use serde::{Deserialize, Serialize};
use shade_lib::document::{Document, Edit, EditData, MaskRestoreError, Preset};
use shade_lib::{to_acescct_f32, AdjustmentOp, FloatImage, LayerId, LayerStack, ToneParams};
use std::collections::HashMap;
use std::sync::Arc;

pub type ImageSources = Arc<HashMap<shade_lib::TextureId, FloatImage>>;

/// The open document plus what the hosts track around it. Its methods take
/// layer indices (the hosts' protocol) and apply [`Edit`]s by layer id.
pub struct EditorState {
    pub doc: Document,
    pub image_sources: ImageSources,
    pub next_texture_id: u64,
    pub source_bit_depth: String,
    pub current_image_hash: Option<String>,
    pub current_image_source: Option<String>,
    pub current_snapshot_id: Option<String>,
    pub next_open_request_id: u64,
    pub active_open_request_id: u64,
}
pub fn texture_id_for_fingerprint(
    fingerprint: &str,
) -> Result<shade_lib::TextureId, String> {
    let prefix = fingerprint
        .get(..16)
        .ok_or_else(|| format!("invalid file hash: {fingerprint}"))?;
    u64::from_str_radix(prefix, 16).map_err(|e| e.to_string())
}
/// Parse a persisted `layers_json` column.
///
/// @deprecated Bare `Vec<LayerEntry>` rows predate `EditData` and are still
/// accepted so old databases keep loading.
pub fn parse_layer_data(json: &str) -> Result<EditData, String> {
    let error = match serde_json::from_str::<EditData>(json) {
        Ok(data) => return Ok(data),
        Err(error) => error,
    };
    if !json.trim_start().starts_with('[') {
        return Err(error.to_string());
    }
    let layers: Vec<shade_lib::LayerEntry> =
        serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(EditData::from_layers(layers))
}
/// Fail with the mask errors of a document load; called once the rest of the
/// load is committed, so it surfaces loudly.
pub fn ensure_masks_restored(mask_errors: Vec<String>) -> Result<(), String> {
    if mask_errors.is_empty() {
        return Ok(());
    }
    Err(mask_errors.join("; "))
}
fn mask_error_strings(errors: Vec<MaskRestoreError>) -> Vec<String> {
    errors.iter().map(ToString::to_string).collect()
}
#[derive(Debug)]
pub struct PersistedEditVersion {
    pub id: String,
    pub data: EditData,
    /// Decoded pixels of the added image layers, by texture id.
    pub images: HashMap<shade_lib::TextureId, FloatImage>,
    /// Edit assets that could not be loaded; the document opens without them.
    pub asset_errors: Vec<String>,
}
impl PersistedEditVersion {
    pub fn new(id: String, data: EditData) -> Self {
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
            doc: Document::new(1920, 1080),
            image_sources: Arc::new(HashMap::new()),
            next_texture_id: 1,
            source_bit_depth: "Unknown".into(),
            current_image_hash: None,
            current_image_source: None,
            current_snapshot_id: None,
            next_open_request_id: 0,
            active_open_request_id: 0,
        }
    }
}
impl EditorState {
    /// Id of the layer at `layer_idx`.
    pub fn layer_id(&self, layer_idx: usize) -> Result<LayerId, String> {
        self.doc
            .layer_id(layer_idx)
            .ok_or_else(|| "layer index out of bounds".to_string())
    }

    /// Index of layer `id`, which exists.
    pub fn layer_index(&self, id: LayerId) -> usize {
        self.doc.layer_index(id).expect("the layer exists")
    }

    /// Apply `edit`; returns the layer it created, if any.
    pub fn edit(&mut self, edit: Edit) -> Result<Option<LayerId>, String> {
        self.doc.apply(edit).map_err(|e| e.to_string())
    }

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
        let mut doc = Document::with_base_image(texture_id, width, height);
        for font in self.doc.stack().fonts().values().filter(|font| font.system) {
            doc.register_system_font(font.family.clone(), font.blob.to_vec());
        }
        doc.apply(Edit::AddAdjustmentLayer {
            ops: vec![AdjustmentOp::Tone(ToneParams::NEUTRAL)],
        })
        .expect("a new document takes an adjustment layer");
        doc.reset_history();
        self.doc = doc;
        self.image_sources = Arc::new(HashMap::from([(texture_id, image)]));
        self.source_bit_depth = source_bit_depth.clone();
        self.current_image_hash = None;
        self.current_image_source = None;
        self.current_snapshot_id = None;
        LayerInfoResponse {
            layer_count: self.doc.stack().layers().len(),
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

    /// Replace the edit layers with `preset`'s, keeping frame and
    /// background. `Ok` holds the mask restore errors.
    pub fn apply_preset(&mut self, preset: Preset) -> Result<Vec<String>, String> {
        self.doc
            .apply_preset(preset)
            .map(mask_error_strings)
            .map_err(|e| e.to_string())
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
        self.replace_with_version(persisted)
    }

    /// [`Self::replace_document`] with a loaded edit version, including its
    /// added image layers' pixels. `Ok` holds mask and asset errors.
    pub fn replace_with_version(
        &mut self,
        persisted: PersistedEditVersion,
    ) -> Result<Vec<String>, String> {
        let mut errors = self.replace_document(persisted.data)?;
        self.add_image_sources(persisted.images);
        errors.extend(persisted.asset_errors);
        Ok(errors)
    }

    /// Replace every part of the document but the base image (layers, masks,
    /// fonts, frame, background, image transform) with persisted edit data.
    /// Added image layers need their sources ([`Self::add_image_sources`]).
    /// `Ok` holds the mask restore errors.
    pub fn replace_document(&mut self, data: EditData) -> Result<Vec<String>, String> {
        self.doc
            .replace_edits(data)
            .map(mask_error_strings)
            .map_err(|e| e.to_string())
    }

    /// Clone what a render worker needs. Errors when no image is loaded.
    pub fn render_state(&self) -> Result<(LayerStack, ImageSources, u32, u32), String> {
        if self.doc.width() == 0 {
            return Err("no image loaded".to_string());
        }
        Ok((
            self.doc.stack().clone(),
            self.image_sources.clone(),
            self.doc.width(),
            self.doc.height(),
        ))
    }

    pub fn layer_stack_info(&self) -> LayerStackInfo {
        let stack = self.doc.stack();
        // Build a single layout engine for all text layers in this snapshot pass.
        // cosmic-text/fontdb init dominates per-call cost (~ms), so amortizing it
        // matters when a document has several text layers.
        let has_text = stack
            .layers()
            .iter()
            .any(|l| matches!(l.layer, shade_lib::Layer::Text { .. }));
        let mut layout_engine =
            has_text.then(|| shade_lib::TextLayoutEngine::new(stack.fonts()));
        let layers = stack
            .layers()
            .iter()
            .map(|l| LayerEntryInfo {
                id: l.id,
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
                    .and_then(|id| stack.mask_params().get(&id))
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
            canvas_width: self.doc.width(),
            canvas_height: self.doc.height(),
            frame: stack.frame().map(|f| FrameValues {
                x: f.x,
                y: f.y,
                width: f.width,
                height: f.height,
            }),
            background_color: stack.background_color(),
            generation: self.doc.revision(),
            can_undo: self.doc.can_undo(),
            can_redo: self.doc.can_redo(),
        }
    }
}
pub fn adjustment_values(ops: &[AdjustmentOp]) -> AdjustmentValues {
    let mut adjustments = AdjustmentValues::default();
    for op in ops {
        match op {
            AdjustmentOp::Tone(params) => adjustments.tone = Some(*params),
            AdjustmentOp::Curves(params) => adjustments.curves = Some(params.clone()),
            AdjustmentOp::LsCurve(params) => adjustments.ls_curve = Some(params.clone()),
            AdjustmentOp::Color(params) => adjustments.color = Some(*params),
            AdjustmentOp::Vignette(params) => adjustments.vignette = Some(*params),
            AdjustmentOp::Sharpen(params) => adjustments.sharpen = Some(*params),
            AdjustmentOp::Grain(params) => adjustments.grain = Some(*params),
            AdjustmentOp::Glow(params) => adjustments.glow = Some(*params),
            AdjustmentOp::Hsl(params) => adjustments.hsl = Some(*params),
            AdjustmentOp::Denoise(params) => adjustments.denoise = Some(*params),
        }
    }
    adjustments
}
