use super::state::{edit_layer_data, EditorState};
use super::text_layers::TextLayerValues;
use serde::{Deserialize, Serialize};
use shade_lib::{
    AdjustmentOp, ColorParams, CurveParams, DenoiseParams, GlowParams, GrainParams,
    HslParams, MaskParams, SharpenParams, ToneParams, VignetteParams,
};

#[derive(Serialize, Deserialize, Debug)]
pub struct SetImageTransformParams {
    pub layer_idx: usize,
    pub tx: f32,
    pub ty: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct SetFrameParams {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct SetArtboardBackgroundParams {
    pub color: Option<[f32; 4]>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct LayerVisibility {
    pub layer_idx: usize,
    pub visible: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct LayerOpacityParams {
    pub layer_idx: usize,
    pub opacity: f32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct RenameLayerParams {
    pub layer_idx: usize,
    pub name: Option<String>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct DeleteLayerParams {
    pub layer_idx: usize,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct MoveLayerParams {
    pub from_idx: usize,
    pub to_idx: usize,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct GroupLayerParams {
    pub layer_idx: usize,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct UngroupParams {
    pub group_idx: usize,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct GroupCollapsedParams {
    pub group_idx: usize,
    pub collapsed: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct StepLayerParams {
    pub layer_idx: usize,
    pub up: bool,
}
impl EditorState {
    pub fn add_layer(&mut self, kind: &str) -> Result<usize, String> {
        Ok(match kind {
            "adjustment" => self.stack.add_adjustment_layer(vec![AdjustmentOp::Tone(ToneParams::NEUTRAL)]),
            "curves" => self
                .stack
                .add_adjustment_layer(vec![AdjustmentOp::Curves(CurveParams::default())]),
            "ls_curve" => self
                .stack
                .add_adjustment_layer(vec![AdjustmentOp::LsCurve(CurveParams::default())]),
            _ => return Err(format!("unknown layer kind: {kind}")),
        })
    }

    /// Add an image layer on top showing `image`, the decoded edit asset
    /// `asset`, fitted inside the document frame and centred on it. Returns
    /// the layer index.
    pub fn add_image_layer(
        &mut self,
        asset: String,
        image: shade_lib::FloatImage,
        name: Option<String>,
    ) -> Result<usize, String> {
        if self.canvas_width == 0 || self.canvas_height == 0 {
            return Err("cannot add an image layer without a loaded image".into());
        }
        let texture_id = super::state::texture_id_for_fingerprint(&asset)?;
        let frame = self.stack.frame_or_full(self.canvas_width, self.canvas_height);
        let (width, height) = (image.width as f32, image.height as f32);
        let scale = (frame.width / width).min(frame.height / height).min(1.0);
        let transform = shade_lib::AffineTransform {
            tx: frame.x + frame.width * 0.5 - width * 0.5,
            ty: frame.y + frame.height * 0.5 - height * 0.5,
            scale_x: scale,
            scale_y: scale,
            rotation: 0.0,
        };
        self.add_image_sources([(texture_id, image)]);
        Ok(self
            .stack
            .add_asset_image_layer(texture_id, asset, transform, name))
    }

    pub fn set_image_transform(
        &mut self,
        params: SetImageTransformParams,
    ) -> Result<(), String> {
        let entry = self
            .stack
            .layers
            .get_mut(params.layer_idx)
            .ok_or_else(|| "layer index out of bounds".to_string())?;
        let shade_lib::Layer::Image { transform, .. } = &mut entry.layer else {
            return Err("target layer is not an image layer".into());
        };
        transform.tx = params.tx;
        transform.ty = params.ty;
        transform.scale_x = params.scale_x;
        transform.scale_y = params.scale_y;
        transform.rotation = params.rotation;
        self.stack.generation += 1;
        Ok(())
    }

    pub fn set_frame(&mut self, params: SetFrameParams) -> Result<(), String> {
        if self.canvas_width == 0 || self.canvas_height == 0 {
            return Err("cannot set frame without a loaded image".into());
        }
        // Mirror shade-wasm engine normalization: round origin, enforce a
        // positive integer extent. Expansion beyond the canvas is allowed.
        self.stack.set_frame(shade_lib::Frame {
            x: params.x.round(),
            y: params.y.round(),
            width: params.width.round().max(1.0),
            height: params.height.round().max(1.0),
        });
        Ok(())
    }

    pub fn set_artboard_background(
        &mut self,
        params: SetArtboardBackgroundParams,
    ) -> Result<(), String> {
        if self.canvas_width == 0 || self.canvas_height == 0 {
            return Err("cannot set background without a loaded image".into());
        }
        self.stack.set_background_color(params.color);
        Ok(())
    }

    pub fn layer_mut(
        &mut self,
        layer_idx: usize,
    ) -> Result<&mut shade_lib::LayerEntry, String> {
        self.stack
            .layers
            .get_mut(layer_idx)
            .ok_or_else(|| "index out of bounds".to_string())
    }

    pub fn set_layer_visible(&mut self, params: LayerVisibility) -> Result<(), String> {
        self.layer_mut(params.layer_idx)?.visible = params.visible;
        self.stack.generation += 1;
        Ok(())
    }

    pub fn set_layer_opacity(
        &mut self,
        params: LayerOpacityParams,
    ) -> Result<(), String> {
        self.layer_mut(params.layer_idx)?.opacity = params.opacity.clamp(0.0, 1.0);
        self.stack.generation += 1;
        Ok(())
    }

    pub fn rename_layer(&mut self, params: RenameLayerParams) -> Result<(), String> {
        self.layer_mut(params.layer_idx)?.name = params
            .name
            .as_ref()
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty());
        self.stack.generation += 1;
        Ok(())
    }

    /// Delete a layer; a group header deletes the group with its members.
    pub fn delete_layer(&mut self, params: DeleteLayerParams) -> Result<(), String> {
        self.layer_mut(params.layer_idx)?;
        for entry in self.stack.layers.drain(self.stack.block(params.layer_idx)) {
            if let Some(mask_id) = entry.mask {
                self.stack.masks.remove(&mask_id);
                self.stack.mask_params.remove(&mask_id);
            }
        }
        self.stack.generation += 1;
        Ok(())
    }

    /// Wrap layer `layer_idx` in a new group; returns the header index.
    pub fn group_layer(&mut self, params: GroupLayerParams) -> Result<usize, String> {
        let entry = self.layer_mut(params.layer_idx)?;
        if entry.layer.is_base_image() || matches!(entry.layer, shade_lib::Layer::Group { .. }) {
            return Err("the base image and groups cannot be grouped".into());
        }
        if entry.grouped {
            return Err("layer is already in a group".into());
        }
        entry.grouped = true;
        let header = params.layer_idx + 1;
        self.stack.layers.insert(
            header,
            shade_lib::LayerEntry {
                layer: shade_lib::Layer::Group { collapsed: false },
                name: None,
                precision: shade_lib::LayerPrecision::Half,
                blend_mode: shade_lib::BlendMode::Normal,
                opacity: 1.0,
                mask: None,
                mask_inverted: false,
                visible: true,
                grouped: false,
            },
        );
        self.stack.generation += 1;
        Ok(header)
    }

    /// Dissolve a group: its members stay in place, ungrouped.
    pub fn ungroup(&mut self, params: UngroupParams) -> Result<(), String> {
        let block = self.group_block(params.group_idx)?;
        for entry in &mut self.stack.layers[block] {
            entry.grouped = false;
        }
        self.stack.layers.remove(params.group_idx);
        self.stack.generation += 1;
        Ok(())
    }

    pub fn set_group_collapsed(&mut self, params: GroupCollapsedParams) -> Result<(), String> {
        self.group_block(params.group_idx)?;
        self.stack.layers[params.group_idx].layer =
            shade_lib::Layer::Group { collapsed: params.collapsed };
        self.stack.generation += 1;
        Ok(())
    }

    /// Members and header of the group headed at `group_idx`.
    pub fn group_block(&self, group_idx: usize) -> Result<std::ops::Range<usize>, String> {
        if group_idx >= self.stack.layers.len() || !self.stack.is_group(group_idx) {
            return Err("not a group".into());
        }
        Ok(self.stack.block(group_idx))
    }

    /// Layers panel up / down arrow. A member at the edge of its group steps
    /// out of it, a layer next to a group steps into it, a group moves as a
    /// whole past its neighbor. Returns the layer's new index, or `None` when
    /// it cannot move further.
    pub fn step_layer(&mut self, params: StepLayerParams) -> Result<Option<usize>, String> {
        let idx = params.layer_idx;
        let layers = &self.stack.layers;
        if idx >= layers.len() {
            return Err("index out of bounds".into());
        }
        if layers[idx].layer.is_base_image() {
            return Ok(None);
        }
        let stack = &self.stack;
        let new_idx = if stack.is_group(idx) {
            // Move the whole group past the neighboring block.
            let block = stack.block(idx);
            if params.up {
                let Some(above) = (block.end < layers.len()).then_some(block.end) else {
                    return Ok(None);
                };
                let above = stack.group_of(above).unwrap_or(above);
                self.move_block(block, above + 1)
            } else {
                let Some(below) = block.start.checked_sub(1).filter(|&b| b > 0) else {
                    return Ok(None);
                };
                let below = stack.block(stack.group_of(below).unwrap_or(below)).start;
                self.move_block(block, below)
            }
        } else if layers[idx].grouped {
            let at_top = stack.is_group(idx + 1);
            let at_bottom = idx == 0 || !layers[idx - 1].grouped;
            match (params.up, at_top, at_bottom) {
                // Leave above the header.
                (true, true, _) => {
                    let entry = self.stack.layers.remove(idx);
                    self.stack.layers.insert(idx + 1, entry);
                    self.stack.layers[idx + 1].grouped = false;
                    idx + 1
                }
                (true, false, _) => {
                    self.stack.layers.swap(idx, idx + 1);
                    idx + 1
                }
                // Leave below the group, in place.
                (false, _, true) => {
                    self.stack.layers[idx].grouped = false;
                    idx
                }
                (false, _, false) => {
                    self.stack.layers.swap(idx, idx - 1);
                    idx - 1
                }
            }
        } else if params.up {
            let Some(above) = (idx + 1 < layers.len()).then_some(idx + 1) else {
                return Ok(None);
            };
            if layers[above].grouped || stack.is_group(above) {
                // Enter the group above as its bottom member, in place.
                self.stack.layers[idx].grouped = true;
                idx
            } else {
                self.stack.layers.swap(idx, above);
                above
            }
        } else {
            let Some(below) = idx.checked_sub(1).filter(|&b| b > 0) else {
                return Ok(None);
            };
            let enters = stack.is_group(below);
            self.stack.layers.swap(idx, below);
            self.stack.layers[below].grouped = enters;
            below
        };
        self.stack.generation += 1;
        Ok(Some(new_idx))
    }

    /// Move the entries in `block` so they land before the entry currently at
    /// `to`; returns the new index of the block's last entry.
    pub fn move_block(&mut self, block: std::ops::Range<usize>, to: usize) -> usize {
        let len = block.len();
        let entries: Vec<_> = self.stack.layers.drain(block.clone()).collect();
        let insert = if to > block.start { to - len } else { to };
        self.stack.layers.splice(insert..insert, entries);
        insert + len - 1
    }

    /// Returns the layer's new index, or `None` when the move is a no-op
    /// (the layer stays at `from_idx` and nothing changed).
    pub fn move_layer(
        &mut self,
        params: MoveLayerParams,
    ) -> Result<Option<usize>, String> {
        let len = self.stack.layers.len();
        if params.from_idx >= len {
            return Err("source index out of bounds".into());
        }
        if params.to_idx > len {
            return Err("target index out of bounds".into());
        }
        let block = self.stack.block(params.from_idx);
        // Anywhere from the block's bottom to just above it is where it already is.
        if (block.start..=block.end).contains(&params.to_idx) {
            return Ok(None);
        }
        let layers = &self.stack.layers;
        // Neighbors at the drop position: the entry below and the one above.
        let below = params.to_idx.checked_sub(1).map(|i| &layers[i]);
        let above = layers.get(params.to_idx);
        let inside_group = above.is_some_and(|a| a.grouped || matches!(a.layer, shade_lib::Layer::Group { .. }))
            && (below.is_some_and(|b| b.grouped)
                || above.is_some_and(|a| matches!(a.layer, shade_lib::Layer::Group { .. })));
        if self.stack.is_group(params.from_idx) {
            // Groups don't nest.
            if inside_group {
                return Ok(None);
            }
        } else {
            self.stack.layers[params.from_idx].grouped = inside_group;
        }
        let moved = self.move_block(block, params.to_idx);
        self.stack.generation += 1;
        Ok(Some(moved))
    }

    /// The document's edits (everything but the base image layer) as JSON:
    /// the persisted edit-version / snapshot shape, with binary data inline.
    pub fn stack_snapshot_json(&self) -> Result<String, String> {
        serde_json::to_string(&edit_layer_data(&self.stack))
            .map_err(|e| e.to_string())
    }

    pub fn replace_stack(&mut self, layers_json: &str) -> Result<Vec<String>, String> {
        let data = serde_json::from_str(layers_json).map_err(|e| e.to_string())?;
        self.replace_document(data, "no image layers to preserve")
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct LayerStackInfo {
    pub layers: Vec<LayerEntryInfo>,
    pub canvas_width: u32,
    pub canvas_height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<FrameValues>,
    pub background_color: Option<[f32; 4]>,
    pub generation: u64,
    pub can_undo: bool,
    pub can_redo: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct MaskParamsInfo {
    pub kind: String,
    // linear
    pub x1: Option<f32>,
    pub y1: Option<f32>,
    pub x2: Option<f32>,
    pub y2: Option<f32>,
    // radial
    pub cx: Option<f32>,
    pub cy: Option<f32>,
    pub radius: Option<f32>,
}
impl From<&MaskParams> for MaskParamsInfo {
    fn from(p: &MaskParams) -> Self {
        match p {
            MaskParams::Linear { x1, y1, x2, y2 } => MaskParamsInfo {
                kind: "linear".into(),
                x1: Some(*x1),
                y1: Some(*y1),
                x2: Some(*x2),
                y2: Some(*y2),
                cx: None,
                cy: None,
                radius: None,
            },
            MaskParams::Radial { cx, cy, radius } => MaskParamsInfo {
                kind: "radial".into(),
                x1: None,
                y1: None,
                x2: None,
                y2: None,
                cx: Some(*cx),
                cy: Some(*cy),
                radius: Some(*radius),
            },
            MaskParams::Brush { .. } => MaskParamsInfo {
                kind: "brush".into(),
                x1: None,
                y1: None,
                x2: None,
                y2: None,
                cx: None,
                cy: None,
                radius: None,
            },
            MaskParams::Subject { .. } => MaskParamsInfo {
                kind: "subject".into(),
                x1: None,
                y1: None,
                x2: None,
                y2: None,
                cx: None,
                cy: None,
                radius: None,
            },
        }
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct LayerEntryInfo {
    pub kind: String,
    /// The document's base image layer (kind `image`): it cannot be deleted,
    /// moved or grouped. Added image layers are `false`.
    #[serde(default)]
    pub base: bool,
    pub name: Option<String>,
    pub visible: bool,
    /// Member of the nearest group header above it.
    pub grouped: bool,
    /// Group headers only: folded in the layers panel.
    pub collapsed: bool,
    pub opacity: f32,
    pub blend_mode: String,
    pub has_mask: bool,
    #[serde(default)]
    pub mask_inverted: bool,
    pub mask_params: Option<MaskParamsInfo>,
    pub adjustments: Option<AdjustmentValues>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<ImageTransformValues>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<TextLayerValues>,
}
/// Affine transform applied to an image layer. Mirrors shade-web's
/// `ImageTransformValues`.
#[derive(Serialize, Deserialize, Debug)]
pub struct ImageTransformValues {
    pub tx: f32,
    pub ty: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    /// Pixel size of the layer's source image, which the transform places
    /// (added image layers need not match the canvas). 0 when unknown.
    #[serde(default)]
    pub source_width: u32,
    #[serde(default)]
    pub source_height: u32,
}
/// The document output frame (crop / canvas bounds) in source-image pixel
/// coordinates. Mirrors shade-web's `FrameValues`.
#[derive(Serialize, Deserialize, Debug)]
pub struct FrameValues {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
/// The adjustments of one layer, by kind. A layer has at most one op of each.
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct AdjustmentValues {
    pub tone: Option<ToneParams>,
    pub curves: Option<CurveParams>,
    pub ls_curve: Option<CurveParams>,
    pub color: Option<ColorParams>,
    pub vignette: Option<VignetteParams>,
    pub sharpen: Option<SharpenParams>,
    pub grain: Option<GrainParams>,
    pub glow: Option<GlowParams>,
    pub hsl: Option<HslParams>,
    pub denoise: Option<DenoiseParams>,
}
