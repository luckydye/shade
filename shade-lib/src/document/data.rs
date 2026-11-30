//! The saved forms of a document's edits: [`EditData`] (an edit version or
//! snapshot) and [`Preset`] (a portable look).

use super::migrate::{migrate_edit_data, migrate_preset, EDIT_DATA_VERSION, PRESET_VERSION};
use super::DocumentError;
use crate::{
    AffineTransform, Error, FontEntry, FontId, Frame, Layer, LayerEntry, LayerId, LayerStack,
    MaskData, MaskId, MaskParams, TextureId,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;

/// A document's edits: every layer but the base image (which reloads from its
/// own source), with what the layers need to render.
///
/// Read saved edits with [`EditData::parse`], which migrates older versions;
/// deserializing directly accepts only the current one.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct EditData {
    /// Format version, [`EDIT_DATA_VERSION`] when written by this build.
    pub version: u32,
    /// The layers above the base image, bottom first.
    pub layers: Vec<LayerEntry>,
    /// How each mask in `layers` was made; masks are rebuilt from these.
    pub mask_params: HashMap<MaskId, MaskParams>,
    /// Fonts referenced by text layers, by their original FontId.
    pub fonts: HashMap<FontId, FontEntry>,
    /// Document output frame (crop / expanded canvas). The image layer is
    /// excluded from persisted layers, so the frame and the image transform are
    /// stored alongside and reapplied on load.
    pub frame: Option<Frame>,
    /// Fill behind all layers; `None` is transparent.
    pub background_color: Option<[f32; 4]>,
    /// Transform of the base image layer.
    pub image_transform: Option<AffineTransform>,
    /// Stored rows only: brush/subject mask PNGs moved to edit assets, by mask
    /// id. Their `mask_params` pixels are empty until loaded back.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub mask_assets: HashMap<MaskId, String>,
    /// Stored rows only: uploaded font files moved to edit assets, by font id.
    /// Their `fonts` blobs are empty until loaded back.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub font_assets: HashMap<FontId, String>,
}

impl EditData {
    /// Parse saved edits of any version, migrating older ones.
    pub fn parse(json: &str) -> Result<Self, DocumentError> {
        let value = serde_json::from_str(json).map_err(|e| DocumentError::Json(e.to_string()))?;
        serde_json::from_value(migrate_edit_data(value)?)
            .map_err(|e| DocumentError::Json(e.to_string()))
    }

    /// Edits without layers.
    pub fn from_layers(layers: Vec<LayerEntry>) -> Self {
        Self {
            version: EDIT_DATA_VERSION,
            layers,
            mask_params: HashMap::new(),
            fonts: HashMap::new(),
            frame: None,
            background_color: None,
            image_transform: None,
            mask_assets: HashMap::new(),
            font_assets: HashMap::new(),
        }
    }

    /// Fails when the edits contain a base image layer: the base image is the
    /// document's own and never part of its edits.
    pub fn ensure_no_base_image(&self) -> Result<(), DocumentError> {
        if self.layers.iter().any(|entry| entry.layer.is_base_image()) {
            return Err(DocumentError::BaseImageInEdits);
        }
        Ok(())
    }

    /// Edit asset hashes of the added image layers.
    pub fn image_layer_assets(&self) -> Vec<(TextureId, String)> {
        self.layers
            .iter()
            .filter_map(|entry| match &entry.layer {
                Layer::Image {
                    texture_id,
                    asset: Some(asset),
                    ..
                } => Some((*texture_id, asset.clone())),
                _ => None,
            })
            .collect()
    }

    /// The stack these edits render: base image `base` on a `width`×`height`
    /// canvas with the edits above it. Fails on any mask that cannot be
    /// restored.
    pub fn build_stack(
        &self,
        base: TextureId,
        width: u32,
        height: u32,
    ) -> Result<LayerStack, DocumentError> {
        self.ensure_no_base_image()?;
        let mut stack = LayerStack::new();
        stack.add_image_layer(base);
        let mask_errors = stack.replace_edits(self.clone(), width, height);
        if !mask_errors.is_empty() {
            return Err(DocumentError::Masks(mask_errors));
        }
        Ok(stack)
    }
}

/// A mask that could not be rebuilt from its saved params. The layer gets an
/// empty mask instead, so its effect is hidden rather than applied everywhere.
#[derive(Debug)]
pub struct MaskRestoreError {
    pub layer: LayerId,
    pub error: Error,
}

impl fmt::Display for MaskRestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "layer {}: mask could not be restored: {}", self.layer.0, self.error)
    }
}

/// A portable look: the edit layers of a document without its pictures.
/// Read saved presets with [`Preset::parse`], which migrates older versions.
#[derive(Serialize, Deserialize, Debug)]
pub struct Preset {
    /// Format version, [`PRESET_VERSION`] when written by this build.
    pub version: u32,
    pub layers: Vec<LayerEntry>,
    pub mask_params: HashMap<MaskId, MaskParams>,
    pub fonts: HashMap<FontId, FontEntry>,
}

impl Preset {
    /// Parse a saved preset of any version, migrating older ones. Image
    /// layers are dropped.
    pub fn parse(json: &str) -> Result<Self, DocumentError> {
        let value = serde_json::from_str(json).map_err(|e| DocumentError::Json(e.to_string()))?;
        let mut preset: Preset = serde_json::from_value(migrate_preset(value)?)
            .map_err(|e| DocumentError::Json(e.to_string()))?;
        strip_image_layers(&mut preset.layers, &mut preset.mask_params);
        Ok(preset)
    }

    /// A preset of the edits in `data`, with binary data inline. Added image
    /// layers are left out: a preset carries a look, not pictures.
    pub fn from_edit_data(mut data: EditData) -> Self {
        strip_image_layers(&mut data.layers, &mut data.mask_params);
        Preset {
            version: PRESET_VERSION,
            layers: data.layers,
            mask_params: data.mask_params,
            fonts: data.fonts,
        }
    }

    /// Edit data applying this preset to an image that is not open (batch
    /// apply): only the non-image layers matter.
    pub fn to_edit_data(&self) -> EditData {
        let mut stack = LayerStack::new();
        stack.add_image_layer(0);
        stack.layers.extend(self.layers.clone());
        stack.assign_layer_ids();
        stack.mask_params = self.mask_params.clone();
        stack.restore_document_fonts(&self.fonts);
        stack.edit_data()
    }
}

/// Drop image layers (and their masks): presets carry looks, not pictures,
/// and must stay portable to other images and machines.
fn strip_image_layers(layers: &mut Vec<LayerEntry>, mask_params: &mut HashMap<MaskId, MaskParams>) {
    layers.retain(|entry| !matches!(entry.layer, Layer::Image { .. }));
    let used: HashSet<_> = layers.iter().filter_map(|entry| entry.mask).collect();
    mask_params.retain(|id, _| used.contains(id));
}

impl LayerStack {
    /// How mask `id` was made, with a brush mask's live pixels encoded into
    /// the params so they are self-contained.
    pub fn synced_mask_params(&self, id: MaskId) -> Option<MaskParams> {
        let params = self.mask_params.get(&id)?;
        Some(match params {
            MaskParams::Brush { .. } => {
                let data = self.masks.get(&id)?;
                MaskParams::Brush {
                    width: data.width,
                    height: data.height,
                    pixels: data.encode_png(),
                }
            }
            _ => params.clone(),
        })
    }

    /// Transform of the base image layer.
    pub fn base_image_transform(&self) -> Option<AffineTransform> {
        self.layers.iter().find_map(|entry| match &entry.layer {
            Layer::Image {
                transform,
                asset: None,
                ..
            } => Some(transform.clone()),
            _ => None,
        })
    }

    fn set_base_image_transform(&mut self, transform: AffineTransform) {
        for entry in self.layers.iter_mut() {
            if let Layer::Image {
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

    /// The stack's edits: every layer but the base image, with the masks
    /// and fonts they use.
    pub fn edit_data(&self) -> EditData {
        let layers: Vec<_> = self
            .layers
            .iter()
            .filter(|entry| !entry.layer.is_base_image())
            .cloned()
            .collect();
        // Persist the fonts referenced by the surviving text layers so reopened
        // documents can lay out their glyphs.
        let mut fonts: HashMap<FontId, FontEntry> = HashMap::new();
        for entry in &layers {
            if let Layer::Text { style, .. } = &entry.layer {
                if let Some(font) = self.fonts.get(&style.font_id) {
                    fonts.insert(style.font_id, font.clone());
                }
            }
        }
        let mask_params = layers
            .iter()
            .filter_map(|entry| entry.mask)
            .filter_map(|id| Some((id, self.synced_mask_params(id)?)))
            .collect();
        EditData {
            frame: self.frame,
            background_color: self.background_color,
            image_transform: self.base_image_transform(),
            mask_params,
            fonts,
            ..EditData::from_layers(layers)
        }
    }

    /// Keep the base image layers and put `layers` above them, rebuilding
    /// their masks from `mask_params` at `width`×`height`.
    fn replace_layers(
        &mut self,
        layers: Vec<LayerEntry>,
        mask_params: &HashMap<MaskId, MaskParams>,
        width: u32,
        height: u32,
    ) -> Vec<MaskRestoreError> {
        self.layers.retain(|entry| entry.layer.is_base_image());
        self.masks.clear();
        self.mask_params.clear();
        let base = self.layers.len();
        self.layers.extend(layers);
        self.assign_layer_ids();
        let mut errors = Vec::new();
        for i in base..self.layers.len() {
            let Some(old_id) = self.layers[i].mask else {
                continue;
            };
            let Some(params) = mask_params.get(&old_id) else {
                self.layers[i].mask = None;
                continue;
            };
            let mask = match params {
                MaskParams::Linear { x1, y1, x2, y2 } => {
                    let mut mask = MaskData::new_empty(width, height);
                    mask.fill_linear_gradient(*x1, *y1, *x2, *y2);
                    mask
                }
                MaskParams::Radial { cx, cy, radius } => {
                    let mut mask = MaskData::new_empty(width, height);
                    mask.fill_radial_gradient(*cx, *cy, *radius);
                    mask
                }
                MaskParams::Brush {
                    width,
                    height,
                    pixels,
                }
                | MaskParams::Subject {
                    width,
                    height,
                    pixels,
                } => MaskData::decode_png(pixels, *width, *height).unwrap_or_else(|error| {
                    errors.push(MaskRestoreError {
                        layer: self.layers[i].id,
                        error,
                    });
                    MaskData::new_empty(*width, *height)
                }),
            };
            self.set_mask_with_params(i, mask, params.clone());
        }
        self.generation += 1;
        errors
    }

    /// Re-register saved fonts so text layers lay out after reload. Legacy ids
    /// migrate onto deterministic family ids; references to fonts that are
    /// missing move to the default font so the layer renders.
    fn restore_document_fonts(&mut self, fonts: &HashMap<FontId, FontEntry>) {
        self.restore_fonts(fonts);
        self.backfill_missing_text_fonts();
    }

    /// Replace everything but the base image (layers, masks, fonts, frame,
    /// background, base image transform) with `data`.
    pub(crate) fn replace_edits(
        &mut self,
        data: EditData,
        width: u32,
        height: u32,
    ) -> Vec<MaskRestoreError> {
        let errors = self.replace_layers(data.layers, &data.mask_params, width, height);
        self.restore_document_fonts(&data.fonts);
        self.frame = data.frame;
        self.background_color = data.background_color;
        if let Some(transform) = data.image_transform {
            self.set_base_image_transform(transform);
        }
        self.generation += 1;
        errors
    }

    /// Replace the edit layers with `preset`'s, keeping frame and background.
    pub(crate) fn apply_preset(
        &mut self,
        preset: Preset,
        width: u32,
        height: u32,
    ) -> Vec<MaskRestoreError> {
        let errors = self.replace_layers(preset.layers, &preset.mask_params, width, height);
        self.restore_document_fonts(&preset.fonts);
        self.generation += 1;
        errors
    }
}
