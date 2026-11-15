//! Inspector adjustment fields: ranges, defaults, labels and how a field
//! change maps onto the layer snapshot values and an `EditParams` for
//! `apply_edit`. Mirrors the sliders of shade-web's `Inspector.tsx`.

use gpui::SharedString;
use shade_app::editor::{
    AdjustmentValues, ColorValues, CurvesValues, EditParams, LsCurveValues,
};
use shade_canvas::curve::{normalize_points, ControlPoint, CurveRange};
use shade_lib::{ColorWheel, CurveControlPoint};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HslChannel {
    Red,
    Green,
    Blue,
}

impl HslChannel {
    pub const ALL: [HslChannel; 3] =
        [HslChannel::Red, HslChannel::Green, HslChannel::Blue];

    pub fn label(self) -> &'static str {
        match self {
            HslChannel::Red => "Red",
            HslChannel::Green => "Green",
            HslChannel::Blue => "Blue",
        }
    }

    /// `HSL_TAB_STYLES[..].accentColor`.
    pub fn accent(self) -> u32 {
        match self {
            HslChannel::Red => 0xf87171,
            HslChannel::Green => 0x4ade80,
            HslChannel::Blue => 0x60a5fa,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// Tonal zone of a color wheel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorZone {
    Lift,
    Gamma,
    Gain,
}

impl ColorZone {
    pub const ALL: [ColorZone; 3] = [ColorZone::Lift, ColorZone::Gamma, ColorZone::Gain];

    pub fn label(self) -> &'static str {
        match self {
            ColorZone::Lift => "Lift",
            ColorZone::Gamma => "Gamma",
            ColorZone::Gain => "Gain",
        }
    }

    /// The fields of this zone's wheel.
    pub fn fields(self) -> [AdjustmentField; 4] {
        use AdjustmentField::*;
        [
            WheelX(self),
            WheelY(self),
            WheelExposure(self),
            WheelSaturation(self),
        ]
    }

    pub fn wheel(self, color: &ColorValues) -> ColorWheel {
        match self {
            ColorZone::Lift => color.lift,
            ColorZone::Gamma => color.gamma,
            ColorZone::Gain => color.gain,
        }
    }

    pub fn wheel_mut(self, color: &mut ColorValues) -> &mut ColorWheel {
        match self {
            ColorZone::Lift => &mut color.lift,
            ColorZone::Gamma => &mut color.gamma,
            ColorZone::Gain => &mut color.gain,
        }
    }
}

/// `AdjustmentOp` an edit replaces as a whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdjustmentOp {
    Tone,
    Color,
    Glow,
    Vignette,
    Sharpen,
    Grain,
    Hsl,
    Denoise,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdjustmentField {
    Exposure,
    Gamma,
    Contrast,
    Blacks,
    Whites,
    Temperature,
    Tint,
    Saturation,
    Vibrancy,
    /// Color wheel puck (vectorscope x / y, unit disk).
    WheelX(ColorZone),
    WheelY(ColorZone),
    WheelExposure(ColorZone),
    WheelSaturation(ColorZone),
    Glow,
    Vignette,
    Sharpen,
    Grain,
    GrainSize,
    DenoiseLuma,
    DenoiseChroma,
    HslHue(HslChannel),
    HslSat(HslChannel),
    HslLum(HslChannel),
}

pub const ICON_PICKER: &[u8] = include_bytes!("../assets/icons/picker.svg");
pub const ICON_RESET: &[u8] = include_bytes!("../assets/icons/reset.svg");
pub const ICON_VECTORSCOPE: &[u8] = include_bytes!("../assets/icons/vectorscope.svg");

impl AdjustmentField {
    pub fn label(self) -> &'static str {
        use AdjustmentField::*;
        match self {
            Exposure => "Exposure",
            Gamma => "Gamma",
            Contrast => "Contrast",
            Blacks => "Blacks",
            Whites => "Whites",
            Temperature => "Temperature",
            Tint => "Tint",
            Saturation | HslSat(_) => "Saturation",
            Vibrancy => "Vibrancy",
            WheelX(_) => "X",
            WheelY(_) => "Y",
            WheelExposure(_) => "Exp",
            WheelSaturation(_) => "Sat",
            Glow => "Glow",
            Vignette => "Vignette",
            Sharpen => "Sharpen",
            Grain => "Grain",
            GrainSize => "Size",
            DenoiseLuma | HslLum(_) => "Luminance",
            DenoiseChroma => "Color",
            HslHue(_) => "Hue",
        }
    }

    pub fn range(self) -> (f32, f32) {
        use AdjustmentField::*;
        match self {
            Exposure => (-5.0, 5.0),
            WheelExposure(_) => (-2.0, 2.0),
            Gamma | Saturation | WheelSaturation(_) => (0.0, 2.0),
            Blacks | Whites => (-0.1, 0.1),
            Glow | Vignette | Sharpen | Grain | DenoiseLuma | DenoiseChroma => (0.0, 1.0),
            GrainSize => (1.0, 8.0),
            _ => (-1.0, 1.0),
        }
    }

    pub fn step(self) -> f32 {
        use AdjustmentField::*;
        match self {
            Exposure | Gamma | Contrast | Blacks | Whites => 0.001,
            _ => 0.01,
        }
    }

    pub fn default_value(self) -> f32 {
        use AdjustmentField::*;
        match self {
            Gamma | Saturation | WheelSaturation(_) | GrainSize => 1.0,
            _ => 0.0,
        }
    }

    pub fn op(self) -> AdjustmentOp {
        use AdjustmentField::*;
        match self {
            Exposure | Gamma | Contrast | Blacks | Whites => AdjustmentOp::Tone,
            Temperature | Tint | Saturation | Vibrancy | WheelX(_) | WheelY(_)
            | WheelExposure(_) | WheelSaturation(_) => AdjustmentOp::Color,
            Glow => AdjustmentOp::Glow,
            Vignette => AdjustmentOp::Vignette,
            Sharpen => AdjustmentOp::Sharpen,
            Grain | GrainSize => AdjustmentOp::Grain,
            DenoiseLuma | DenoiseChroma => AdjustmentOp::Denoise,
            HslHue(_) | HslSat(_) | HslLum(_) => AdjustmentOp::Hsl,
        }
    }

    /// Value label: two decimals for tone and HSL sliders, percent-like
    /// integers (`valueLabel`) for the rest, one decimal for grain size.
    pub fn format(self, value: f32) -> SharedString {
        use AdjustmentField::*;
        match self {
            Exposure | Gamma | Contrast | Blacks | Whites | WheelExposure(_)
            | WheelSaturation(_) | HslHue(_) | HslSat(_) | HslLum(_) => {
                format!("{value:.2}").into()
            }
            GrainSize => format!("{value:.1}").into(),
            _ => shade_canvas::curve::value_label(f64::from(value), 100.0).into(),
        }
    }

    pub fn value(self, values: &AdjustmentValues) -> f32 {
        use AdjustmentField::*;
        let tone = values.tone.unwrap_or_default();
        let color = values.color.unwrap_or_default();
        let hsl = |f: fn(&shade_app::editor::HslValues) -> [f32; 3],
                   channel: HslChannel| {
            values
                .hsl
                .as_ref()
                .map_or(0.0, |hsl| f(hsl)[channel.index()])
        };
        match self {
            Exposure => tone.exposure,
            Gamma => tone.gamma,
            Contrast => tone.contrast,
            Blacks => tone.blacks,
            Whites => tone.whites,
            Temperature => color.temperature,
            Tint => color.tint,
            Saturation => color.saturation,
            Vibrancy => color.vibrancy,
            WheelX(zone) => zone.wheel(&color).x,
            WheelY(zone) => zone.wheel(&color).y,
            WheelExposure(zone) => zone.wheel(&color).exposure,
            WheelSaturation(zone) => zone.wheel(&color).saturation,
            Glow => values.glow.as_ref().map_or(0.0, |v| v.amount),
            Vignette => values.vignette.as_ref().map_or(0.0, |v| v.amount),
            Sharpen => values.sharpen.as_ref().map_or(0.0, |v| v.amount),
            Grain => values.grain.as_ref().map_or(0.0, |v| v.amount),
            GrainSize => values.grain.as_ref().map_or(1.0, |v| v.size),
            DenoiseLuma => values.denoise.as_ref().map_or(0.0, |v| v.luma_strength),
            DenoiseChroma => values.denoise.as_ref().map_or(0.0, |v| v.chroma_strength),
            HslHue(c) => hsl(|h| [h.red_hue, h.green_hue, h.blue_hue], c),
            HslSat(c) => hsl(|h| [h.red_sat, h.green_sat, h.blue_sat], c),
            HslLum(c) => hsl(|h| [h.red_lum, h.green_lum, h.blue_lum], c),
        }
    }

    pub fn clamp(self, value: f32) -> f32 {
        let (min, max) = self.range();
        value.clamp(min, max)
    }

    /// Write the (clamped) field into `values`.
    pub fn set(self, values: &mut AdjustmentValues, value: f32) {
        use AdjustmentField::*;
        let value = self.clamp(value);
        match self {
            Exposure | Gamma | Contrast | Blacks | Whites => {
                let tone = values.tone.get_or_insert_with(Default::default);
                *match self {
                    Exposure => &mut tone.exposure,
                    Gamma => &mut tone.gamma,
                    Contrast => &mut tone.contrast,
                    Blacks => &mut tone.blacks,
                    _ => &mut tone.whites,
                } = value;
            }
            Temperature | Tint | Saturation | Vibrancy | WheelX(_) | WheelY(_)
            | WheelExposure(_) | WheelSaturation(_) => {
                let color = values.color.get_or_insert_with(Default::default);
                *match self {
                    Temperature => &mut color.temperature,
                    Tint => &mut color.tint,
                    Saturation => &mut color.saturation,
                    WheelX(zone) => &mut zone.wheel_mut(color).x,
                    WheelY(zone) => &mut zone.wheel_mut(color).y,
                    WheelExposure(zone) => &mut zone.wheel_mut(color).exposure,
                    WheelSaturation(zone) => &mut zone.wheel_mut(color).saturation,
                    _ => &mut color.vibrancy,
                } = value;
            }
            Glow => values.glow.get_or_insert_with(Default::default).amount = value,
            Vignette => {
                values.vignette.get_or_insert_with(Default::default).amount = value
            }
            Sharpen => values.sharpen.get_or_insert_with(Default::default).amount = value,
            Grain => values.grain.get_or_insert_with(Default::default).amount = value,
            GrainSize => values.grain.get_or_insert_with(Default::default).size = value,
            DenoiseLuma => {
                values
                    .denoise
                    .get_or_insert_with(Default::default)
                    .luma_strength = value
            }
            DenoiseChroma => {
                values
                    .denoise
                    .get_or_insert_with(Default::default)
                    .chroma_strength = value
            }
            HslHue(c) | HslSat(c) | HslLum(c) => {
                let h = values.hsl.get_or_insert_with(Default::default);
                let [red, green, blue] = match self {
                    HslHue(_) => [&mut h.red_hue, &mut h.green_hue, &mut h.blue_hue],
                    HslSat(_) => [&mut h.red_sat, &mut h.green_sat, &mut h.blue_sat],
                    _ => [&mut h.red_lum, &mut h.green_lum, &mut h.blue_lum],
                };
                *match c {
                    HslChannel::Red => red,
                    HslChannel::Green => green,
                    HslChannel::Blue => blue,
                } = value;
            }
        }
    }

    /// Set the field in `values` and return the edit that applies the whole
    /// resulting op to layer `layer_idx`.
    pub fn apply(
        self,
        values: &mut AdjustmentValues,
        value: f32,
        layer_idx: usize,
    ) -> EditParams {
        self.set(values, value);
        op_params(values, self.op(), layer_idx)
    }
}

/// The `apply_edit` params that write `op` of `values` as a whole.
pub fn op_params(
    values: &AdjustmentValues,
    op: AdjustmentOp,
    layer_idx: usize,
) -> EditParams {
    let base = EditParams {
        layer_idx,
        ..Default::default()
    };
    match op {
        AdjustmentOp::Tone => {
            let tone = values.tone.unwrap_or_default();
            EditParams {
                op: "tone".into(),
                exposure: Some(tone.exposure),
                contrast: Some(tone.contrast),
                blacks: Some(tone.blacks),
                whites: Some(tone.whites),
                highlights: Some(tone.highlights),
                shadows: Some(tone.shadows),
                gamma: Some(tone.gamma),
                ..base
            }
        }
        AdjustmentOp::Color => {
            let color = values.color.unwrap_or_default();
            EditParams {
                op: "color".into(),
                saturation: Some(color.saturation),
                vibrancy: Some(color.vibrancy),
                temperature: Some(color.temperature),
                tint: Some(color.tint),
                color_lift: Some(color.lift),
                color_gamma: Some(color.gamma),
                color_gain: Some(color.gain),
                ..base
            }
        }
        AdjustmentOp::Glow => EditParams {
            op: "glow".into(),
            glow_amount: Some(AdjustmentField::Glow.value(values)),
            ..base
        },
        AdjustmentOp::Vignette => EditParams {
            op: "vignette".into(),
            vignette_amount: Some(AdjustmentField::Vignette.value(values)),
            ..base
        },
        AdjustmentOp::Sharpen => EditParams {
            op: "sharpen".into(),
            sharpen_amount: Some(AdjustmentField::Sharpen.value(values)),
            ..base
        },
        AdjustmentOp::Grain => EditParams {
            op: "grain".into(),
            grain_amount: Some(AdjustmentField::Grain.value(values)),
            grain_size: Some(AdjustmentField::GrainSize.value(values)),
            ..base
        },
        AdjustmentOp::Denoise => EditParams {
            op: "denoise".into(),
            denoise_luma_strength: Some(AdjustmentField::DenoiseLuma.value(values)),
            denoise_chroma_strength: Some(AdjustmentField::DenoiseChroma.value(values)),
            denoise_mode: Some(values.denoise.as_ref().map_or(0, |d| d.mode)),
            ..base
        },
        AdjustmentOp::Hsl => {
            let hsl = |f: fn(HslChannel) -> AdjustmentField, c| Some(f(c).value(values));
            use AdjustmentField::{HslHue, HslLum, HslSat};
            use HslChannel::{Blue, Green, Red};
            EditParams {
                op: "hsl".into(),
                red_hue: hsl(HslHue, Red),
                red_sat: hsl(HslSat, Red),
                red_lum: hsl(HslLum, Red),
                green_hue: hsl(HslHue, Green),
                green_sat: hsl(HslSat, Green),
                green_lum: hsl(HslLum, Green),
                blue_hue: hsl(HslHue, Blue),
                blue_sat: hsl(HslSat, Blue),
                blue_lum: hsl(HslLum, Blue),
                ..base
            }
        }
    }
}

/// Tone curve ("Tone Curves") or luminance-vs-saturation curve.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CurveKind {
    Tone,
    Ls,
}

impl CurveKind {
    pub fn range(self) -> CurveRange {
        match self {
            CurveKind::Tone => CurveRange::Tone,
            CurveKind::Ls => CurveRange::Ls,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CurveKind::Tone => "Tone Curves",
            CurveKind::Ls => "Luminance vs Saturation",
        }
    }

    /// Stored control points, normalized; the identity curve through the
    /// sample indices when the layer has none (`defaultCurvePoints`).
    pub fn points(self, values: &AdjustmentValues) -> Vec<ControlPoint> {
        let stored = match self {
            CurveKind::Tone => values
                .curves
                .as_ref()
                .and_then(|c| c.control_points.as_ref()),
            CurveKind::Ls => values
                .ls_curve
                .as_ref()
                .and_then(|c| c.control_points.as_ref()),
        };
        let points: Vec<ControlPoint> = match stored {
            Some(points) if !points.is_empty() => points
                .iter()
                .map(|p| ControlPoint {
                    x: f64::from(p.x),
                    y: f64::from(p.y),
                })
                .collect(),
            _ => {
                let identity = self.range().identity_lut();
                shade_canvas::curve::CURVE_SAMPLE_INDICES
                    .iter()
                    .map(|&x| ControlPoint {
                        x: x as f64,
                        y: identity[x],
                    })
                    .collect()
            }
        };
        normalize_points(&points, self.range())
    }

    /// y an endpoint snaps back to on double-click.
    pub fn endpoint_reset_y(self, point: ControlPoint) -> f64 {
        match self {
            CurveKind::Tone if point.x == shade_canvas::curve::CURVE_MIN_X => 0.0,
            _ => 1.0,
        }
    }

    /// Store `points` (normalized) in `values` and return the edit.
    pub fn apply(
        self,
        values: &mut AdjustmentValues,
        points: &[ControlPoint],
        layer_idx: usize,
    ) -> EditParams {
        let points: Vec<CurveControlPoint> = normalize_points(points, self.range())
            .into_iter()
            .map(|p| CurveControlPoint {
                x: p.x as f32,
                y: p.y as f32,
            })
            .collect();
        let lut = shade_lib::build_curve_lut_from_points(&points, self.range());
        match self {
            CurveKind::Tone => {
                values.curves = Some(CurvesValues {
                    lut_r: shade_lib::linear_lut(),
                    lut_g: shade_lib::linear_lut(),
                    lut_b: shade_lib::linear_lut(),
                    lut_master: lut,
                    per_channel: false,
                    control_points: Some(points.clone()),
                })
            }
            CurveKind::Ls => {
                values.ls_curve = Some(LsCurveValues {
                    lut,
                    control_points: Some(points.clone()),
                })
            }
        }
        EditParams {
            layer_idx,
            op: match self {
                CurveKind::Tone => "curves",
                CurveKind::Ls => "ls_curve",
            }
            .into(),
            curve_points: Some(points),
            ..Default::default()
        }
    }
}
