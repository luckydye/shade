use super::state::{
    base_image_transform, set_base_image_transform, synced_mask_params, EditorState,
};
use super::text_layers::TextLayerValues;
use serde::{Deserialize, Serialize};
use shade_lib::{linear_lut, AdjustmentOp, CurveControlPoint, MaskParams};
use std::collections::HashMap;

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
/// Serialized non-image part of the stack, exchanged with the frontend for
/// undo/redo (`get_stack_snapshot` / `replace_stack`).
#[derive(Serialize, Deserialize)]
pub struct StackSnapshot {
    pub layers: Vec<shade_lib::LayerEntry>,
    pub mask_params: HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
    #[serde(default)]
    pub frame: Option<shade_lib::Frame>,
    #[serde(default)]
    pub background_color: Option<[f32; 4]>,
    /// Transform of the (excluded) base image layer, persisted separately since
    /// the image layer itself is preserved/rebuilt from the source on load.
    #[serde(default)]
    pub image_transform: Option<shade_lib::AffineTransform>,
}

impl EditorState {
    pub fn add_layer(&mut self, kind: &str) -> Result<usize, String> {
        Ok(match kind {
            "adjustment" => self.stack.add_adjustment_layer(vec![AdjustmentOp::Tone {
                exposure: 0.0,
                contrast: 0.0,
                blacks: 0.0,
                whites: 0.0,
                highlights: 0.0,
                shadows: 0.0,
                gamma: 1.0,
            }]),
            "curves" => self.stack.add_adjustment_layer(vec![AdjustmentOp::Curves {
                lut_r: linear_lut(),
                lut_g: linear_lut(),
                lut_b: linear_lut(),
                lut_master: linear_lut(),
                per_channel: false,
                control_points: None,
            }]),
            "ls_curve" => self.stack.add_adjustment_layer(vec![AdjustmentOp::LsCurve {
                lut: linear_lut(),
                control_points: None,
            }]),
            _ => return Err(format!("unknown layer kind: {kind}")),
        })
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

    pub fn delete_layer(&mut self, params: DeleteLayerParams) -> Result<(), String> {
        if let Some(mask_id) = self.layer_mut(params.layer_idx)?.mask {
            self.stack.masks.remove(&mask_id);
        }
        self.stack.layers.remove(params.layer_idx);
        self.stack.generation += 1;
        Ok(())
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
        if params.to_idx == params.from_idx || params.to_idx == params.from_idx + 1 {
            return Ok(None);
        }
        let entry = self.stack.layers.remove(params.from_idx);
        let insert_idx = if params.to_idx > params.from_idx {
            params.to_idx - 1
        } else {
            params.to_idx
        };
        self.stack.layers.insert(insert_idx, entry);
        self.stack.generation += 1;
        Ok(Some(insert_idx))
    }

    pub fn stack_snapshot_json(&self) -> Result<String, String> {
        let non_image: Vec<_> = self
            .stack
            .layers
            .iter()
            .filter(|l| !matches!(l.layer, shade_lib::Layer::Image { .. }))
            .cloned()
            .collect();
        let mut mp = HashMap::new();
        for layer in &non_image {
            if let Some(mask_id) = layer.mask {
                if self.stack.mask_params.contains_key(&mask_id) {
                    let params = synced_mask_params(&self.stack, mask_id)
                        .ok_or_else(|| "brush mask data missing".to_string())?;
                    mp.insert(mask_id, params);
                }
            }
        }
        serde_json::to_string(&StackSnapshot {
            layers: non_image,
            mask_params: mp,
            frame: self.stack.frame,
            background_color: self.stack.background_color,
            image_transform: base_image_transform(&self.stack),
        })
        .map_err(|e| e.to_string())
    }

    pub fn replace_stack(&mut self, layers_json: &str) -> Result<(), String> {
        let snap: StackSnapshot =
            serde_json::from_str(layers_json).map_err(|e| e.to_string())?;
        self.replace_non_image_layers(
            snap.layers,
            &snap.mask_params,
            "no image layers to preserve",
        )?;
        self.stack.frame = snap.frame;
        self.stack.background_color = snap.background_color;
        if let Some(transform) = snap.image_transform {
            set_base_image_transform(&mut self.stack, transform);
        }
        self.stack.generation += 1;
        Ok(())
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
        }
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct LayerEntryInfo {
    pub kind: String,
    pub name: Option<String>,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: String,
    pub has_mask: bool,
    pub mask_params: Option<MaskParamsInfo>,
    pub adjustments: Option<AdjustmentValues>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<ImageTransformValues>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<TextLayerValues>,
}
/// Affine transform applied to an image layer. Mirrors shade-ui's
/// `ImageTransformValues`.
#[derive(Serialize, Deserialize, Debug)]
pub struct ImageTransformValues {
    pub tx: f32,
    pub ty: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
}
/// The document output frame (crop / canvas bounds) in source-image pixel
/// coordinates. Mirrors shade-ui's `FrameValues`.
#[derive(Serialize, Deserialize, Debug)]
pub struct FrameValues {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct AdjustmentValues {
    pub tone: Option<ToneValues>,
    pub curves: Option<CurvesValues>,
    pub ls_curve: Option<LsCurveValues>,
    pub color: Option<ColorValues>,
    pub vignette: Option<VignetteValues>,
    pub sharpen: Option<SharpenValues>,
    pub grain: Option<GrainValues>,
    pub glow: Option<GlowValues>,
    pub hsl: Option<HslValues>,
    pub denoise: Option<DenoiseValues>,
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct DenoiseValues {
    pub luma_strength: f32,
    pub chroma_strength: f32,
    pub mode: u32,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct ToneValues {
    pub exposure: f32,
    pub contrast: f32,
    pub blacks: f32,
    pub whites: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub gamma: f32,
}
/// Neutral tone (matches shade-ui `DEFAULT_TONE`).
impl Default for ToneValues {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 0.0,
            blacks: 0.0,
            whites: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            gamma: 1.0,
        }
    }
}
/// Neutral color (matches shade-ui `DEFAULT_COLOR`).
impl Default for ColorValues {
    fn default() -> Self {
        Self {
            saturation: 1.0,
            vibrancy: 0.0,
            temperature: 0.0,
            tint: 0.0,
        }
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct CurvesValues {
    pub lut_r: Vec<f32>,
    pub lut_g: Vec<f32>,
    pub lut_b: Vec<f32>,
    pub lut_master: Vec<f32>,
    pub per_channel: bool,
    pub control_points: Option<Vec<CurveControlPoint>>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct LsCurveValues {
    pub lut: Vec<f32>,
    pub control_points: Option<Vec<CurveControlPoint>>,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct ColorValues {
    pub saturation: f32,
    pub vibrancy: f32,
    pub temperature: f32,
    pub tint: f32,
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct VignetteValues {
    pub amount: f32,
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct SharpenValues {
    pub amount: f32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct GrainValues {
    pub amount: f32,
    pub size: f32,
}
/// Neutral grain (matches shade-ui `DEFAULT_GRAIN`).
impl Default for GrainValues {
    fn default() -> Self {
        Self {
            amount: 0.0,
            size: 1.0,
        }
    }
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct GlowValues {
    pub amount: f32,
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct HslValues {
    pub red_hue: f32,
    pub red_sat: f32,
    pub red_lum: f32,
    pub green_hue: f32,
    pub green_sat: f32,
    pub green_lum: f32,
    pub blue_hue: f32,
    pub blue_sat: f32,
    pub blue_lum: f32,
}
