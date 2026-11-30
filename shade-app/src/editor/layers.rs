use super::state::EditorState;
use super::text_layers::TextLayerValues;
use serde::{Deserialize, Serialize};
pub use shade_lib::document::LayerKind;
use shade_lib::document::Edit;
use shade_lib::{
    AdjustmentOp, BlendMode, ColorParams, CurveParams, DenoiseParams, GlowParams, GrainParams,
    HslParams, LayerId, MaskParams, SharpenParams, ToneParams, VignetteParams,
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
    /// Add an adjustment layer of `kind` on top; returns its index.
    pub fn add_layer(&mut self, kind: NewLayerKind) -> Result<usize, String> {
        let op = match kind {
            NewLayerKind::Adjustment => AdjustmentOp::Tone(ToneParams::NEUTRAL),
            NewLayerKind::Curves => AdjustmentOp::Curves(CurveParams::default()),
            NewLayerKind::LsCurve => AdjustmentOp::LsCurve(CurveParams::default()),
        };
        let id = self.edit(Edit::AddAdjustmentLayer { ops: vec![op] })?;
        Ok(self.layer_index(id.expect("adding a layer creates one")))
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
        let texture_id = super::state::texture_id_for_fingerprint(&asset)?;
        let id = self.edit(Edit::AddImageLayer {
            texture_id,
            asset,
            width: image.width,
            height: image.height,
            name,
        })?;
        self.add_image_sources([(texture_id, image)]);
        Ok(self.layer_index(id.expect("adding a layer creates one")))
    }

    pub fn set_image_transform(
        &mut self,
        params: SetImageTransformParams,
    ) -> Result<(), String> {
        let layer = self.layer_id(params.layer_idx)?;
        let transform = shade_lib::AffineTransform {
            tx: params.tx,
            ty: params.ty,
            scale_x: params.scale_x,
            scale_y: params.scale_y,
            rotation: params.rotation,
        };
        self.edit(Edit::SetImageTransform { layer, transform }).map(drop)
    }

    pub fn set_frame(&mut self, params: SetFrameParams) -> Result<(), String> {
        self.edit(Edit::SetFrame(shade_lib::Frame {
            x: params.x,
            y: params.y,
            width: params.width,
            height: params.height,
        }))
        .map(drop)
    }

    pub fn set_artboard_background(
        &mut self,
        params: SetArtboardBackgroundParams,
    ) -> Result<(), String> {
        self.edit(Edit::SetBackground(params.color)).map(drop)
    }

    pub fn set_layer_visible(&mut self, params: LayerVisibility) -> Result<(), String> {
        let layer = self.layer_id(params.layer_idx)?;
        self.edit(Edit::SetLayerVisible {
            layer,
            visible: params.visible,
        })
        .map(drop)
    }

    pub fn set_layer_opacity(
        &mut self,
        params: LayerOpacityParams,
    ) -> Result<(), String> {
        let layer = self.layer_id(params.layer_idx)?;
        self.edit(Edit::SetLayerOpacity {
            layer,
            opacity: params.opacity,
        })
        .map(drop)
    }

    pub fn rename_layer(&mut self, params: RenameLayerParams) -> Result<(), String> {
        let layer = self.layer_id(params.layer_idx)?;
        self.edit(Edit::RenameLayer {
            layer,
            name: params.name,
        })
        .map(drop)
    }

    /// Delete a layer; a group header deletes the group with its members.
    pub fn delete_layer(&mut self, params: DeleteLayerParams) -> Result<(), String> {
        let layer = self.layer_id(params.layer_idx)?;
        self.edit(Edit::DeleteLayer { layer }).map(drop)
    }

    /// Wrap layer `layer_idx` in a new group; returns the header index.
    pub fn group_layer(&mut self, params: GroupLayerParams) -> Result<usize, String> {
        let layer = self.layer_id(params.layer_idx)?;
        let header = self.edit(Edit::GroupLayer { layer })?;
        Ok(self.layer_index(header.expect("grouping creates a header")))
    }

    /// Dissolve a group: its members stay in place, ungrouped.
    pub fn ungroup(&mut self, params: UngroupParams) -> Result<(), String> {
        let group = self.layer_id(params.group_idx)?;
        self.edit(Edit::Ungroup { group }).map(drop)
    }

    pub fn set_group_collapsed(&mut self, params: GroupCollapsedParams) -> Result<(), String> {
        let group = self.layer_id(params.group_idx)?;
        self.edit(Edit::SetGroupCollapsed {
            group,
            collapsed: params.collapsed,
        })
        .map(drop)
    }

    /// Layers panel up / down arrow ([`Edit::StepLayer`]). Returns the
    /// layer's new index, or `None` when it cannot move further.
    pub fn step_layer(&mut self, params: StepLayerParams) -> Result<Option<usize>, String> {
        let layer = self.layer_id(params.layer_idx)?;
        self.moved(layer, Edit::StepLayer { layer, up: params.up })
    }

    /// Returns the layer's new index, or `None` when the move is a no-op
    /// (the layer stays at `from_idx` and nothing changed).
    pub fn move_layer(
        &mut self,
        params: MoveLayerParams,
    ) -> Result<Option<usize>, String> {
        let layer = self.layer_id(params.from_idx)?;
        if params.to_idx > self.doc.stack().layers().len() {
            return Err("target index out of bounds".into());
        }
        self.moved(layer, Edit::MoveLayer { layer, to: params.to_idx })
    }

    /// Apply the move `edit` of `layer`; its new index, or `None` when it
    /// did not move.
    fn moved(&mut self, layer: LayerId, edit: Edit) -> Result<Option<usize>, String> {
        let revision = self.doc.revision();
        self.edit(edit)?;
        Ok((self.doc.revision() != revision).then(|| self.layer_index(layer)))
    }

    /// The document's edits (everything but the base image layer) as JSON:
    /// the persisted edit-version / snapshot shape, with binary data inline.
    pub fn stack_snapshot_json(&self) -> Result<String, String> {
        serde_json::to_string(&self.doc.edit_data()).map_err(|e| e.to_string())
    }

    pub fn replace_stack(&mut self, layers_json: &str) -> Result<Vec<String>, String> {
        let data = shade_lib::document::EditData::parse(layers_json).map_err(|e| e.to_string())?;
        self.replace_document(data)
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
/// A mask's shape in the host protocol.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MaskKind {
    Linear,
    Radial,
    Brush,
    Subject,
}

/// The op a new adjustment layer starts with ([`EditorState::add_layer`]).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NewLayerKind {
    /// Neutral tone.
    Adjustment,
    Curves,
    LsCurve,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct MaskParamsInfo {
    pub kind: MaskKind,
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
                kind: MaskKind::Linear,
                x1: Some(*x1),
                y1: Some(*y1),
                x2: Some(*x2),
                y2: Some(*y2),
                cx: None,
                cy: None,
                radius: None,
            },
            MaskParams::Radial { cx, cy, radius } => MaskParamsInfo {
                kind: MaskKind::Radial,
                x1: None,
                y1: None,
                x2: None,
                y2: None,
                cx: Some(*cx),
                cy: Some(*cy),
                radius: Some(*radius),
            },
            MaskParams::Brush { .. } => MaskParamsInfo {
                kind: MaskKind::Brush,
                x1: None,
                y1: None,
                x2: None,
                y2: None,
                cx: None,
                cy: None,
                radius: None,
            },
            MaskParams::Subject { .. } => MaskParamsInfo {
                kind: MaskKind::Subject,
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
    /// Stable across edits and saving, unlike the index.
    pub id: LayerId,
    pub kind: LayerKind,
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
    pub blend_mode: BlendMode,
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
