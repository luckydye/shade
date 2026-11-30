use super::state::EditorState;
use serde::{Deserialize, Serialize};
use shade_lib::document::Edit;
use shade_lib::{
    AdjustmentOp, ColorParams, ColorWheel, CurveControlPoint, CurveParams, DenoiseMode,
    DenoiseParams, GlowParams, GrainParams, HslParams, SharpenParams, ToneParams, VignetteParams,
};

/// The adjustment an [`EditParams`] sets. Serialized snake_case (`"tone"`,
/// `"ls_curve"`, ...).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AdjustmentKind {
    #[default]
    Tone,
    Color,
    Curves,
    LsCurve,
    Vignette,
    Sharpen,
    Grain,
    Glow,
    Hsl,
    Denoise,
}

#[derive(Serialize, Deserialize, Debug, Default)]
pub struct EditParams {
    pub layer_idx: usize,
    pub op: AdjustmentKind,
    pub exposure: Option<f32>,
    pub contrast: Option<f32>,
    pub blacks: Option<f32>,
    pub whites: Option<f32>,
    pub highlights: Option<f32>,
    pub shadows: Option<f32>,
    pub gamma: Option<f32>,

    pub curve_points: Option<Vec<CurveControlPoint>>,
    pub saturation: Option<f32>,
    pub vibrancy: Option<f32>,
    pub temperature: Option<f32>,
    pub tint: Option<f32>,
    pub color_lift: Option<ColorWheel>,
    pub color_gamma: Option<ColorWheel>,
    pub color_gain: Option<ColorWheel>,
    pub vignette_amount: Option<f32>,
    pub sharpen_amount: Option<f32>,
    pub grain_amount: Option<f32>,
    pub grain_size: Option<f32>,
    pub glow_amount: Option<f32>,
    pub red_hue: Option<f32>,
    pub red_sat: Option<f32>,
    pub red_lum: Option<f32>,
    pub green_hue: Option<f32>,
    pub green_sat: Option<f32>,
    pub green_lum: Option<f32>,
    pub blue_hue: Option<f32>,
    pub blue_sat: Option<f32>,
    pub blue_lum: Option<f32>,
    pub denoise_luma_strength: Option<f32>,
    pub denoise_chroma_strength: Option<f32>,
    pub denoise_mode: Option<u32>,
}
impl EditorState {
    /// Set the op `params.op` of adjustment layer `params.layer_idx` from
    /// `params`. Fields `params` leaves out take their neutral values, except
    /// for grain, which keeps the current ones.
    pub fn apply_edit(&mut self, params: EditParams) -> Result<(), String> {
        let layer = self.layer_id(params.layer_idx)?;
        let shade_lib::Layer::Adjustment { ops } = &self.doc.stack().layers()[params.layer_idx].layer
        else {
            return Err("target layer is not editable by apply_edit".into());
        };
        let op = match params.op {
            AdjustmentKind::Tone => AdjustmentOp::Tone(ToneParams {
                exposure: params.exposure.unwrap_or(0.0),
                contrast: params.contrast.unwrap_or(0.0),
                blacks: params.blacks.unwrap_or(0.0),
                whites: params.whites.unwrap_or(0.0),
                highlights: params.highlights.unwrap_or(0.0),
                shadows: params.shadows.unwrap_or(0.0),
                gamma: params.gamma.unwrap_or(1.0),
            }),
            AdjustmentKind::Color => AdjustmentOp::Color(ColorParams {
                saturation: params.saturation.unwrap_or(1.0),
                vibrancy: params.vibrancy.unwrap_or(0.0),
                temperature: params.temperature.unwrap_or(0.0),
                tint: params.tint.unwrap_or(0.0),
                lift: params.color_lift.unwrap_or_default(),
                gamma: params.color_gamma.unwrap_or_default(),
                gain: params.color_gain.unwrap_or_default(),
            }),
            AdjustmentKind::Curves => AdjustmentOp::Curves(CurveParams {
                control_points: params.curve_points.ok_or("missing curve_points")?,
            }),
            AdjustmentKind::LsCurve => AdjustmentOp::LsCurve(CurveParams {
                control_points: params.curve_points.ok_or("missing curve_points")?,
            }),
            AdjustmentKind::Vignette => AdjustmentOp::Vignette(VignetteParams {
                amount: params.vignette_amount.unwrap_or(0.0),
                ..Default::default()
            }),
            AdjustmentKind::Sharpen => AdjustmentOp::Sharpen(SharpenParams {
                amount: params.sharpen_amount.unwrap_or(0.0),
                threshold: 0.1,
            }),
            AdjustmentKind::Grain => {
                let existing = ops
                    .iter()
                    .find_map(|op| match op {
                        AdjustmentOp::Grain(p) => Some(*p),
                        _ => None,
                    })
                    .unwrap_or_default();
                AdjustmentOp::Grain(GrainParams {
                    amount: params.grain_amount.unwrap_or(existing.amount),
                    size: params.grain_size.unwrap_or(existing.size),
                    ..existing
                })
            }
            AdjustmentKind::Glow => AdjustmentOp::Glow(GlowParams {
                amount: params.glow_amount.unwrap_or(0.0),
            }),
            AdjustmentKind::Hsl => AdjustmentOp::Hsl(HslParams {
                red_hue: params.red_hue.unwrap_or(0.0),
                red_sat: params.red_sat.unwrap_or(0.0),
                red_lum: params.red_lum.unwrap_or(0.0),
                green_hue: params.green_hue.unwrap_or(0.0),
                green_sat: params.green_sat.unwrap_or(0.0),
                green_lum: params.green_lum.unwrap_or(0.0),
                blue_hue: params.blue_hue.unwrap_or(0.0),
                blue_sat: params.blue_sat.unwrap_or(0.0),
                blue_lum: params.blue_lum.unwrap_or(0.0),
            }),
            AdjustmentKind::Denoise => AdjustmentOp::Denoise(DenoiseParams {
                luma_strength: params.denoise_luma_strength.unwrap_or(0.0),
                chroma_strength: params.denoise_chroma_strength.unwrap_or(0.0),
                mode: DenoiseMode::try_from(params.denoise_mode.unwrap_or(0))?,
            }),
        };
        self.edit(Edit::SetAdjustment { layer, op }).map(drop)
    }
}
