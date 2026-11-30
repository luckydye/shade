//! An editable document: a [`LayerStack`] changed only through [`Edit`]s,
//! with undo history.
//!
//! ```
//! use shade_lib::document::{Document, Edit};
//! use shade_lib::{AdjustmentOp, ToneParams};
//!
//! let mut doc = Document::with_base_image(1, 640, 480);
//! let layer = doc
//!     .apply(Edit::AddAdjustmentLayer { ops: vec![AdjustmentOp::Tone(ToneParams::NEUTRAL)] })
//!     .unwrap()
//!     .expect("adding a layer creates one");
//! doc.record(0.0);
//! doc.apply(Edit::SetLayerOpacity { layer, opacity: 0.5 }).unwrap();
//! doc.record(1_000.0);
//! assert!(doc.undo());
//! assert_eq!(doc.stack().layers()[1].opacity, 1.0);
//! ```

mod data;
mod history;
mod migrate;

pub use data::{EditData, MaskRestoreError, Preset};
pub use history::{HISTORY_LIMIT, HISTORY_MERGE_MS};
pub use migrate::{EDIT_DATA_VERSION, PRESET_VERSION};

use crate::{
    AdjustmentOp, AffineTransform, BlendMode, FontId, Frame, Layer, LayerEntry, LayerId,
    LayerStack, MaskData, MaskParams, TextContent, TextStyle, TextureId,
};
use history::History;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Range;

/// A change to a [`Document`]. Layers are addressed by [`LayerId`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Edit {
    /// Add an adjustment layer on top applying `ops` in order.
    AddAdjustmentLayer { ops: Vec<AdjustmentOp> },
    /// Add an image layer on top showing the `width`×`height` source
    /// `texture_id` (the edit asset `asset`), fitted inside the frame and
    /// centred on it.
    AddImageLayer {
        texture_id: TextureId,
        asset: String,
        width: u32,
        height: u32,
        name: Option<String>,
    },
    /// Add a text layer on top. An unregistered `font_id` uses the default font.
    AddTextLayer {
        content: String,
        font_id: FontId,
        size_px: f32,
    },
    /// Delete a layer; a group header deletes the group with its members.
    DeleteLayer { layer: LayerId },
    /// Move a layer (a group with its members) so it lands before the layer
    /// currently at index `to` (`to == len` moves it to the top). Group
    /// membership follows the drop position; groups don't nest.
    MoveLayer { layer: LayerId, to: usize },
    /// Step a layer one place up or down: a member at the edge of its group
    /// steps out of it, a layer next to a group steps into it, a group moves
    /// as a whole past its neighbor.
    StepLayer { layer: LayerId, up: bool },
    /// Wrap a layer in a new group.
    GroupLayer { layer: LayerId },
    /// Dissolve a group: its members stay in place, ungrouped.
    Ungroup { group: LayerId },
    /// Fold or unfold a group in the layers panel.
    SetGroupCollapsed { group: LayerId, collapsed: bool },
    SetLayerVisible { layer: LayerId, visible: bool },
    /// Opacity, clamped to `0..=1`.
    SetLayerOpacity { layer: LayerId, opacity: f32 },
    /// Rename a layer; a blank name clears it.
    RenameLayer { layer: LayerId, name: Option<String> },
    SetBlendMode { layer: LayerId, blend_mode: BlendMode },
    /// Set an adjustment layer's op of `op`'s kind, or add it.
    SetAdjustment { layer: LayerId, op: AdjustmentOp },
    /// Replace a layer's mask with a new one.
    SetMask { layer: LayerId, mask: NewMask },
    RemoveMask { layer: LayerId },
    /// Interpret the layer's mask inverted when compositing.
    SetMaskInverted { layer: LayerId, inverted: bool },
    /// Move layer `from`'s mask, with its inversion, onto `to`, or with
    /// `copy` give `to` a copy of it. A mask already on `to` is replaced.
    TransferMask {
        from: LayerId,
        to: LayerId,
        copy: bool,
    },
    /// Stamp one soft round dab onto a layer's mask, or erase with it.
    StampBrush {
        layer: LayerId,
        cx: f32,
        cy: f32,
        radius: f32,
        softness: f32,
        erase: bool,
    },
    SetTextContent { layer: LayerId, content: String },
    /// Replace a text layer's style. A non-positive size or line height keeps
    /// the current one.
    SetTextStyle { layer: LayerId, style: TextStyle },
    SetTextTransform {
        layer: LayerId,
        transform: AffineTransform,
    },
    SetImageTransform {
        layer: LayerId,
        transform: AffineTransform,
    },
    /// Set the output region, rounded to whole pixels and at least 1×1. It
    /// may extend beyond the canvas.
    SetFrame(Frame),
    /// Set the fill behind all layers (`None` is transparent).
    SetBackground(Option<[f32; 4]>),
}

/// A mask to create with [`Edit::SetMask`]; gradients are in canvas pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum NewMask {
    Linear { x1: f32, y1: f32, x2: f32, y2: f32 },
    Radial { cx: f32, cy: f32, radius: f32 },
    /// An empty mask to paint with [`Edit::StampBrush`].
    Brush,
    /// A canvas-sized R8 alpha buffer, e.g. from a subject segmenter.
    Subject { pixels: Vec<u8> },
}

/// The kind of a [`Layer`]. Serialized lowercase (`"image"`, `"adjustment"`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayerKind {
    Image,
    Adjustment,
    Text,
    Group,
}

impl LayerKind {
    pub fn of(layer: &Layer) -> Self {
        match layer {
            Layer::Image { .. } => LayerKind::Image,
            Layer::Adjustment { .. } => LayerKind::Adjustment,
            Layer::Text { .. } => LayerKind::Text,
            Layer::Group { .. } => LayerKind::Group,
        }
    }
}

/// Why a document operation failed.
#[derive(Debug)]
pub enum DocumentError {
    UnknownLayer(LayerId),
    /// The edit needs a layer of kind `expected`.
    WrongLayerKind { layer: LayerId, expected: LayerKind },
    /// The base image and group headers cannot be grouped.
    NotGroupable(LayerId),
    AlreadyGrouped(LayerId),
    NoMask(LayerId),
    /// A subject mask that is not canvas-sized.
    MaskSize { width: u32, height: u32 },
    /// The canvas is empty (no image loaded).
    EmptyCanvas,
    /// The document has no base image to put edits above.
    NoBaseImage,
    /// Saved edits must not contain the base image layer.
    BaseImageInEdits,
    /// Masks that could not be restored while loading.
    Masks(Vec<MaskRestoreError>),
    PresetVersion(u32),
    /// Edits saved by a newer build, in a version this one does not know.
    EditDataVersion(u32),
    Json(String),
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DocumentError::UnknownLayer(id) => write!(f, "no layer with id {}", id.0),
            DocumentError::WrongLayerKind { layer, expected } => {
                write!(f, "layer {} is not a {expected:?} layer", layer.0)
            }
            DocumentError::NotGroupable(id) => {
                write!(f, "layer {} cannot be grouped: the base image and groups cannot", id.0)
            }
            DocumentError::AlreadyGrouped(id) => write!(f, "layer {} is already in a group", id.0),
            DocumentError::NoMask(id) => write!(f, "layer {} has no mask", id.0),
            DocumentError::MaskSize { width, height } => {
                write!(f, "mask is {width}x{height}, not the canvas size")
            }
            DocumentError::EmptyCanvas => write!(f, "no image is loaded"),
            DocumentError::NoBaseImage => write!(f, "the document has no base image"),
            DocumentError::BaseImageInEdits => {
                write!(f, "saved edits cannot contain the base image layer")
            }
            DocumentError::Masks(errors) => {
                let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
                write!(f, "{}", errors.join("; "))
            }
            DocumentError::PresetVersion(version) => {
                write!(f, "unsupported preset version: {version}")
            }
            DocumentError::EditDataVersion(version) => {
                write!(f, "unsupported edit data version: {version}")
            }
            DocumentError::Json(error) => write!(f, "invalid JSON: {error}"),
        }
    }
}

impl std::error::Error for DocumentError {}

/// A layer stack on a fixed-size canvas, changed through [`Edit`]s, with
/// undo history. Callers decide what an undo step is: [`Self::record`] after
/// the edits that make one up.
pub struct Document {
    stack: LayerStack,
    width: u32,
    height: u32,
    history: History,
}

impl Document {
    /// A document without layers on a `width`×`height` canvas.
    pub fn new(width: u32, height: u32) -> Self {
        Self::from_stack(LayerStack::new(), width, height)
    }

    /// A document showing the canvas-sized image `base` as its base layer.
    pub fn with_base_image(base: TextureId, width: u32, height: u32) -> Self {
        let mut stack = LayerStack::new();
        stack.add_image_layer(base);
        Self::from_stack(stack, width, height)
    }

    /// Edit `stack`; its state is the undo baseline.
    pub fn from_stack(mut stack: LayerStack, width: u32, height: u32) -> Self {
        stack.assign_layer_ids();
        let mut history = History::default();
        history.reset(&stack);
        Self {
            stack,
            width,
            height,
            history,
        }
    }

    /// The layers, for reading and rendering.
    pub fn stack(&self) -> &LayerStack {
        &self.stack
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Changes with every change to the document, including undo and redo.
    pub fn revision(&self) -> u64 {
        self.stack.generation
    }

    /// Id of the layer at `index`.
    pub fn layer_id(&self, index: usize) -> Option<LayerId> {
        self.stack.layers.get(index).map(|entry| entry.id)
    }

    /// Index of layer `id`.
    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.stack.layer_index(id)
    }

    /// Apply `edit`. Returns the layer it created, if any.
    pub fn apply(&mut self, edit: Edit) -> Result<Option<LayerId>, DocumentError> {
        let stack = &mut self.stack;
        match edit {
            Edit::AddAdjustmentLayer { ops } => {
                let idx = stack.add_adjustment_layer(ops);
                return Ok(Some(stack.layers[idx].id));
            }
            Edit::AddImageLayer {
                texture_id,
                asset,
                width,
                height,
                name,
            } => {
                self.ensure_canvas()?;
                let frame = self.stack.frame_or_full(self.width, self.height);
                let (width, height) = (width as f32, height as f32);
                let scale = (frame.width / width).min(frame.height / height).min(1.0);
                let transform = AffineTransform {
                    tx: frame.x + frame.width * 0.5 - width * 0.5,
                    ty: frame.y + frame.height * 0.5 - height * 0.5,
                    scale_x: scale,
                    scale_y: scale,
                    rotation: 0.0,
                };
                let idx = self
                    .stack
                    .add_asset_image_layer(texture_id, asset, transform, name);
                return Ok(Some(self.stack.layers[idx].id));
            }
            Edit::AddTextLayer {
                content,
                font_id,
                size_px,
            } => {
                let font_id = if stack.fonts.contains_key(&font_id) {
                    font_id
                } else {
                    stack.default_font_id()
                };
                let mut style = TextStyle::new(font_id, size_px);
                style.color = [1.0, 1.0, 1.0, 1.0];
                let idx = stack.add_text_layer(TextContent::new(content), style);
                return Ok(Some(stack.layers[idx].id));
            }
            Edit::DeleteLayer { layer } => {
                let idx = self.index(layer)?;
                for entry in self.stack.layers.drain(self.stack.block(idx)) {
                    if let Some(mask_id) = entry.mask {
                        self.stack.masks.remove(&mask_id);
                        self.stack.mask_params.remove(&mask_id);
                    }
                }
            }
            // Both bump the revision only when the layer moved.
            Edit::MoveLayer { layer, to } => return self.move_layer(layer, to).map(|()| None),
            Edit::StepLayer { layer, up } => return self.step_layer(layer, up).map(|()| None),
            Edit::GroupLayer { layer } => return self.group_layer(layer).map(Some),
            Edit::Ungroup { group } => {
                let block = self.group_block(group)?;
                let header = block.end - 1;
                for entry in &mut self.stack.layers[block] {
                    entry.grouped = false;
                }
                self.stack.layers.remove(header);
            }
            Edit::SetGroupCollapsed { group, collapsed } => {
                let header = self.group_block(group)?.end - 1;
                self.stack.layers[header].layer = Layer::Group { collapsed };
            }
            Edit::SetLayerVisible { layer, visible } => self.entry(layer)?.visible = visible,
            Edit::SetLayerOpacity { layer, opacity } => {
                self.entry(layer)?.opacity = opacity.clamp(0.0, 1.0)
            }
            Edit::RenameLayer { layer, name } => {
                self.entry(layer)?.name = name
                    .map(|name| name.trim().to_string())
                    .filter(|name| !name.is_empty())
            }
            Edit::SetBlendMode { layer, blend_mode } => {
                self.entry(layer)?.blend_mode = blend_mode
            }
            Edit::SetAdjustment { layer, op } => {
                let Layer::Adjustment { ops } = &mut self.entry(layer)?.layer else {
                    return Err(wrong_kind(layer, LayerKind::Adjustment));
                };
                let kind = std::mem::discriminant(&op);
                match ops.iter_mut().find(|o| std::mem::discriminant(*o) == kind) {
                    Some(existing) => *existing = op,
                    None => ops.push(op),
                }
            }
            Edit::SetMask { layer, mask } => self.set_mask(layer, mask)?,
            Edit::RemoveMask { layer } => {
                let idx = self.index(layer)?;
                self.stack.remove_mask(idx);
            }
            Edit::SetMaskInverted { layer, inverted } => {
                let entry = self.entry(layer)?;
                if entry.mask.is_none() {
                    return Err(DocumentError::NoMask(layer));
                }
                if entry.mask_inverted == inverted {
                    return Ok(None);
                }
                entry.mask_inverted = inverted;
            }
            Edit::TransferMask { from, to, copy } => self.transfer_mask(from, to, copy)?,
            Edit::StampBrush {
                layer,
                cx,
                cy,
                radius,
                softness,
                erase,
            } => {
                let mask_id = self.entry(layer)?.mask.ok_or(DocumentError::NoMask(layer))?;
                self.stack
                    .masks
                    .get_mut(&mask_id)
                    .expect("a layer's mask is in the mask store")
                    .stamp_brush(cx, cy, radius, softness, erase);
            }
            Edit::SetTextContent { layer, content } => {
                *self.text_layer(layer)?.0 = TextContent::new(content)
            }
            Edit::SetTextStyle { layer, mut style } => {
                let current = self.text_layer(layer)?.1;
                // cosmic-text panics on a zero line height, and a transient 0
                // (e.g. a cleared input field) must not reach the document.
                if !(style.size_px > 0.0) {
                    style.size_px = current.size_px;
                }
                if !(style.line_height > 0.0) {
                    style.line_height = current.line_height;
                }
                *current = style;
            }
            Edit::SetTextTransform {
                layer,
                transform,
            } => *self.text_layer(layer)?.2 = transform,
            Edit::SetImageTransform {
                layer,
                transform,
            } => {
                let Layer::Image {
                    transform: current,
                    ..
                } = &mut self.entry(layer)?.layer
                else {
                    return Err(wrong_kind(layer, LayerKind::Image));
                };
                *current = transform;
            }
            Edit::SetFrame(frame) => {
                self.ensure_canvas()?;
                self.stack.set_frame(Frame {
                    x: frame.x.round(),
                    y: frame.y.round(),
                    width: frame.width.round().max(1.0),
                    height: frame.height.round().max(1.0),
                });
            }
            Edit::SetBackground(color) => {
                self.ensure_canvas()?;
                self.stack.set_background_color(color);
            }
        }
        self.stack.generation += 1;
        Ok(None)
    }

    /// Replace everything but the base image with saved `data`. Masks that
    /// cannot be rebuilt are left empty and returned.
    pub fn replace_edits(
        &mut self,
        data: EditData,
    ) -> Result<Vec<MaskRestoreError>, DocumentError> {
        data.ensure_no_base_image()?;
        self.ensure_base_image()?;
        Ok(self.stack.replace_edits(data, self.width, self.height))
    }

    /// Replace the edit layers with `preset`'s, keeping frame and background.
    /// Masks that cannot be rebuilt are left empty and returned.
    pub fn apply_preset(
        &mut self,
        preset: Preset,
    ) -> Result<Vec<MaskRestoreError>, DocumentError> {
        self.ensure_base_image()?;
        Ok(self.stack.apply_preset(preset, self.width, self.height))
    }

    /// The document's edits in their saved form.
    pub fn edit_data(&self) -> EditData {
        self.stack.edit_data()
    }

    /// Register a font; returns its id. Not an undoable edit: fonts are a
    /// registry text layers refer to.
    pub fn add_font(&mut self, family: impl Into<String>, blob: Vec<u8>) -> FontId {
        self.stack.add_font(family, blob)
    }

    /// Register a font the host provides (e.g. one fetched at runtime) as a
    /// system font: kept across documents, stripped from saved data.
    pub fn register_system_font(&mut self, family: impl Into<String>, blob: Vec<u8>) {
        self.stack.register_system_font(family, blob);
        self.stack.rehydrate_system_fonts();
    }

    /// Make sure the bundled system fonts are registered; returns the default
    /// font for new text.
    pub fn ensure_system_fonts(&mut self) -> FontId {
        self.stack.ensure_system_fonts()
    }

    /// Drop fonts no text layer uses; returns how many.
    pub fn remove_unused_fonts(&mut self) -> usize {
        self.stack.remove_unused_fonts()
    }

    /// Record the current state as an undo step if it changed. Changes within
    /// [`HISTORY_MERGE_MS`] of the previous record merge into its step, so a
    /// slider drag undoes as a unit. `now_ms` is the caller's clock.
    pub fn record(&mut self, now_ms: f64) {
        self.history.record(&self.stack, now_ms);
    }

    /// Record the current state as its own undo step if it changed. Discrete
    /// gestures (a brush stroke) never merge with the step before them.
    pub fn record_step(&mut self, now_ms: f64) {
        self.history.record_step(&self.stack, now_ms);
    }

    /// Forget the undo history; the current state becomes the baseline.
    pub fn reset_history(&mut self) {
        self.history.reset(&self.stack);
    }

    /// Step back. `false` when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.history.undo(&mut self.stack)
    }

    /// Step forward. `false` when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        self.history.redo(&mut self.stack)
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    fn ensure_canvas(&self) -> Result<(), DocumentError> {
        if self.width == 0 || self.height == 0 {
            return Err(DocumentError::EmptyCanvas);
        }
        Ok(())
    }

    fn ensure_base_image(&self) -> Result<(), DocumentError> {
        if !self.stack.layers.iter().any(|entry| entry.layer.is_base_image()) {
            return Err(DocumentError::NoBaseImage);
        }
        Ok(())
    }

    fn index(&self, layer: LayerId) -> Result<usize, DocumentError> {
        self.stack
            .layer_index(layer)
            .ok_or(DocumentError::UnknownLayer(layer))
    }

    fn entry(&mut self, layer: LayerId) -> Result<&mut LayerEntry, DocumentError> {
        let idx = self.index(layer)?;
        Ok(&mut self.stack.layers[idx])
    }

    fn text_layer(
        &mut self,
        layer: LayerId,
    ) -> Result<(&mut TextContent, &mut TextStyle, &mut AffineTransform), DocumentError> {
        let Layer::Text {
            content,
            style,
            transform,
        } = &mut self.entry(layer)?.layer
        else {
            return Err(wrong_kind(layer, LayerKind::Text));
        };
        Ok((content, style, transform))
    }

    /// Members and header of group `group`.
    fn group_block(&self, group: LayerId) -> Result<Range<usize>, DocumentError> {
        let idx = self.index(group)?;
        if !self.stack.is_group(idx) {
            return Err(wrong_kind(group, LayerKind::Group));
        }
        Ok(self.stack.block(idx))
    }

    fn group_layer(&mut self, layer: LayerId) -> Result<LayerId, DocumentError> {
        let idx = self.index(layer)?;
        let entry = &self.stack.layers[idx];
        if entry.layer.is_base_image() || matches!(entry.layer, Layer::Group { .. }) {
            return Err(DocumentError::NotGroupable(layer));
        }
        if entry.grouped {
            return Err(DocumentError::AlreadyGrouped(layer));
        }
        self.stack.layers[idx].grouped = true;
        let id = self.stack.new_layer_id();
        self.stack
            .layers
            .insert(idx + 1, LayerEntry::new(id, Layer::Group { collapsed: false }));
        self.stack.generation += 1;
        Ok(id)
    }

    /// Move the entries in `block` so they land before the entry currently at
    /// `to`.
    fn move_block(&mut self, block: Range<usize>, to: usize) {
        let len = block.len();
        let entries: Vec<_> = self.stack.layers.drain(block.clone()).collect();
        let insert = if to > block.start { to - len } else { to };
        self.stack.layers.splice(insert..insert, entries);
    }

    fn move_layer(&mut self, layer: LayerId, to: usize) -> Result<(), DocumentError> {
        let from = self.index(layer)?;
        let layers = &self.stack.layers;
        let to = to.min(layers.len());
        let block = self.stack.block(from);
        // Anywhere from the block's bottom to just above it is where it already is.
        if (block.start..=block.end).contains(&to) {
            return Ok(());
        }
        // Neighbors at the drop position: the entry below and the one above.
        let below = to.checked_sub(1).map(|i| &layers[i]);
        let above = layers.get(to);
        let is_header = |entry: &LayerEntry| matches!(entry.layer, Layer::Group { .. });
        let inside_group = above.is_some_and(|a| a.grouped || is_header(a))
            && (below.is_some_and(|b| b.grouped) || above.is_some_and(is_header));
        if self.stack.is_group(from) {
            // Groups don't nest.
            if inside_group {
                return Ok(());
            }
        } else {
            self.stack.layers[from].grouped = inside_group;
        }
        self.move_block(block, to);
        self.stack.generation += 1;
        Ok(())
    }

    fn step_layer(&mut self, layer: LayerId, up: bool) -> Result<(), DocumentError> {
        let idx = self.index(layer)?;
        let stack = &self.stack;
        let layers = &stack.layers;
        if layers[idx].layer.is_base_image() {
            return Ok(());
        }
        if stack.is_group(idx) {
            // Move the whole group past the neighboring block.
            let block = stack.block(idx);
            if up {
                if block.end >= layers.len() {
                    return Ok(());
                }
                let above = stack.group_of(block.end).unwrap_or(block.end);
                self.move_block(block, above + 1);
            } else {
                let Some(below) = block.start.checked_sub(1).filter(|&b| b > 0) else {
                    return Ok(());
                };
                let below = stack.block(stack.group_of(below).unwrap_or(below)).start;
                self.move_block(block, below);
            }
        } else if layers[idx].grouped {
            let at_top = stack.is_group(idx + 1);
            let at_bottom = idx == 0 || !layers[idx - 1].grouped;
            let layers = &mut self.stack.layers;
            match (up, at_top, at_bottom) {
                // Leave above the header.
                (true, true, _) => {
                    let mut entry = layers.remove(idx);
                    entry.grouped = false;
                    layers.insert(idx + 1, entry);
                }
                (true, false, _) => layers.swap(idx, idx + 1),
                // Leave below the group, in place.
                (false, _, true) => layers[idx].grouped = false,
                (false, _, false) => layers.swap(idx, idx - 1),
            }
        } else if up {
            if idx + 1 >= layers.len() {
                return Ok(());
            }
            let above = idx + 1;
            if layers[above].grouped || stack.is_group(above) {
                // Enter the group above as its bottom member, in place.
                self.stack.layers[idx].grouped = true;
            } else {
                self.stack.layers.swap(idx, above);
            }
        } else {
            let Some(below) = idx.checked_sub(1).filter(|&b| b > 0) else {
                return Ok(());
            };
            let enters = stack.is_group(below);
            self.stack.layers.swap(idx, below);
            self.stack.layers[below].grouped = enters;
        }
        self.stack.generation += 1;
        Ok(())
    }

    fn set_mask(&mut self, layer: LayerId, mask: NewMask) -> Result<(), DocumentError> {
        let idx = self.index(layer)?;
        let (width, height) = (self.width, self.height);
        let mut data = MaskData::new_empty(width, height);
        let params = match mask {
            NewMask::Linear { x1, y1, x2, y2 } => {
                data.fill_linear_gradient(x1, y1, x2, y2);
                MaskParams::Linear { x1, y1, x2, y2 }
            }
            NewMask::Radial { cx, cy, radius } => {
                data.fill_radial_gradient(cx, cy, radius);
                MaskParams::Radial { cx, cy, radius }
            }
            // Pixels live in the mask store; params get them synced on save
            // (`LayerStack::synced_mask_params`), so history clones stay small.
            NewMask::Brush => MaskParams::Brush {
                width,
                height,
                pixels: Vec::new(),
            },
            NewMask::Subject { pixels } => {
                if pixels.len() != width as usize * height as usize {
                    return Err(DocumentError::MaskSize { width, height });
                }
                data = MaskData::from_r8(width, height, pixels)
                    .expect("pixel count matches the canvas");
                MaskParams::Subject {
                    width,
                    height,
                    pixels: data.encode_png(),
                }
            }
        };
        self.stack.set_mask_with_params(idx, data, params);
        Ok(())
    }

    fn transfer_mask(
        &mut self,
        from: LayerId,
        to: LayerId,
        copy: bool,
    ) -> Result<(), DocumentError> {
        let to_idx = self.index(to)?;
        let from_idx = self.index(from)?;
        let source = &self.stack.layers[from_idx];
        let id = source.mask.ok_or(DocumentError::NoMask(from))?;
        let inverted = source.mask_inverted;
        if from_idx == to_idx {
            return Ok(());
        }
        self.stack.remove_mask(to_idx);
        if copy {
            let mask = self.stack.masks[&id].clone();
            match self.stack.mask_params.get(&id).cloned() {
                Some(params) => self.stack.set_mask_with_params(to_idx, mask, params),
                None => self.stack.set_mask(to_idx, mask),
            };
        } else {
            let source = &mut self.stack.layers[from_idx];
            source.mask = None;
            source.mask_inverted = false;
            self.stack.layers[to_idx].mask = Some(id);
        }
        self.stack.layers[to_idx].mask_inverted = inverted;
        Ok(())
    }
}

fn wrong_kind(layer: LayerId, expected: LayerKind) -> DocumentError {
    DocumentError::WrongLayerKind { layer, expected }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Base image and two adjustments; the first has an inverted radial mask.
    fn doc_with_mask() -> (Document, LayerId, LayerId) {
        let mut doc = Document::with_base_image(1, 64, 64);
        let add = |doc: &mut Document| {
            doc.apply(Edit::AddAdjustmentLayer { ops: Vec::new() })
                .unwrap()
                .unwrap()
        };
        let (a, b) = (add(&mut doc), add(&mut doc));
        doc.apply(Edit::SetMask {
            layer: a,
            mask: NewMask::Radial {
                cx: 10.0,
                cy: 10.0,
                radius: 5.0,
            },
        })
        .unwrap();
        doc.apply(Edit::SetMaskInverted {
            layer: a,
            inverted: true,
        })
        .unwrap();
        (doc, a, b)
    }

    #[test]
    fn moving_a_mask_takes_it_and_its_inversion_off_the_source() {
        let (mut doc, a, b) = doc_with_mask();
        let id = doc.stack().layers[1].mask.unwrap();
        doc.apply(Edit::TransferMask {
            from: a,
            to: b,
            copy: false,
        })
        .unwrap();
        let layers = &doc.stack().layers;
        assert_eq!(layers[1].mask, None);
        assert!(!layers[1].mask_inverted);
        assert_eq!(layers[2].mask, Some(id));
        assert!(layers[2].mask_inverted);
        assert_eq!(doc.stack().masks.len(), 1);
    }

    #[test]
    fn copying_a_mask_gives_the_target_its_own_and_replaces_its_old_one() {
        let (mut doc, a, b) = doc_with_mask();
        doc.apply(Edit::SetMask {
            layer: b,
            mask: NewMask::Brush,
        })
        .unwrap();
        let layers = &doc.stack().layers;
        let (source, replaced) = (layers[1].mask.unwrap(), layers[2].mask.unwrap());
        doc.apply(Edit::TransferMask {
            from: a,
            to: b,
            copy: true,
        })
        .unwrap();
        let stack = doc.stack();
        let copy = stack.layers[2].mask.unwrap();
        assert_eq!(stack.layers[1].mask, Some(source));
        assert_ne!(copy, source);
        assert!(!stack.masks.contains_key(&replaced), "the old target mask is dropped");
        assert!(matches!(
            stack.mask_params.get(&copy),
            Some(MaskParams::Radial { .. })
        ));
        assert!(stack.layers[2].mask_inverted);
    }

    #[test]
    fn layer_ids_survive_moves_and_saving() {
        let (mut doc, a, b) = doc_with_mask();
        doc.apply(Edit::StepLayer { layer: a, up: true }).unwrap();
        assert_eq!(doc.layer_index(a), Some(2));
        assert_eq!(doc.layer_index(b), Some(1));
        let mut reopened = Document::with_base_image(1, 64, 64);
        reopened.replace_edits(doc.edit_data()).unwrap();
        assert_eq!(reopened.layer_index(a), Some(2));
        assert_eq!(reopened.layer_index(b), Some(1));
        let base = reopened.layer_id(0).unwrap();
        assert!(base != a && base != b, "the base image keeps a distinct id");
    }

    #[test]
    fn undo_never_reissues_a_layer_id() {
        let mut doc = Document::with_base_image(1, 64, 64);
        doc.record(0.0);
        let undone = doc
            .apply(Edit::AddAdjustmentLayer { ops: Vec::new() })
            .unwrap()
            .unwrap();
        doc.record(1_000.0);
        assert!(doc.undo());
        let added = doc
            .apply(Edit::AddAdjustmentLayer { ops: Vec::new() })
            .unwrap()
            .unwrap();
        assert_ne!(added, undone);
    }
}
