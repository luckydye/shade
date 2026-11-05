//! Inspector adjustment fields: ranges, labels and how a field change maps
//! onto the layer snapshot values and an `EditParams` for `apply_edit`.

use gpui::SharedString;
use shade_app::editor::{AdjustmentValues, EditParams};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdjustmentField {
    Exposure,
    Contrast,
    Saturation,
    Vibrancy,
    Temperature,
    Tint,
}

impl AdjustmentField {
    pub const ALL: [AdjustmentField; 6] = [
        AdjustmentField::Exposure,
        AdjustmentField::Contrast,
        AdjustmentField::Saturation,
        AdjustmentField::Vibrancy,
        AdjustmentField::Temperature,
        AdjustmentField::Tint,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AdjustmentField::Exposure => "Exposure",
            AdjustmentField::Contrast => "Contrast",
            AdjustmentField::Saturation => "Saturation",
            AdjustmentField::Vibrancy => "Vibrancy",
            AdjustmentField::Temperature => "Temperature",
            AdjustmentField::Tint => "Tint",
        }
    }

    /// Slider range, matching shade-ui's Inspector.
    pub fn range(self) -> (f32, f32) {
        match self {
            AdjustmentField::Exposure => (-5.0, 5.0),
            AdjustmentField::Saturation => (0.0, 2.0),
            _ => (-1.0, 1.0),
        }
    }

    pub fn format(self, value: f32) -> SharedString {
        match self {
            AdjustmentField::Exposure => format!("{value:+.2} ev").into(),
            _ => format!("{value:.2}").into(),
        }
    }

    pub fn value(self, values: &AdjustmentValues) -> f32 {
        let tone = values.tone.unwrap_or_default();
        let color = values.color.unwrap_or_default();
        match self {
            AdjustmentField::Exposure => tone.exposure,
            AdjustmentField::Contrast => tone.contrast,
            AdjustmentField::Saturation => color.saturation,
            AdjustmentField::Vibrancy => color.vibrancy,
            AdjustmentField::Temperature => color.temperature,
            AdjustmentField::Tint => color.tint,
        }
    }

    /// Set the field in `values` and return the edit that applies the whole
    /// resulting op to layer `layer_idx`.
    pub fn apply(self, values: &mut AdjustmentValues, value: f32, layer_idx: usize) -> EditParams {
        let (min, max) = self.range();
        let value = value.clamp(min, max);
        match self {
            AdjustmentField::Exposure | AdjustmentField::Contrast => {
                let tone = values.tone.get_or_insert_with(Default::default);
                match self {
                    AdjustmentField::Exposure => tone.exposure = value,
                    _ => tone.contrast = value,
                }
                EditParams {
                    layer_idx,
                    op: "tone".into(),
                    exposure: Some(tone.exposure),
                    contrast: Some(tone.contrast),
                    blacks: Some(tone.blacks),
                    whites: Some(tone.whites),
                    highlights: Some(tone.highlights),
                    shadows: Some(tone.shadows),
                    gamma: Some(tone.gamma),
                    ..Default::default()
                }
            }
            AdjustmentField::Saturation
            | AdjustmentField::Vibrancy
            | AdjustmentField::Temperature
            | AdjustmentField::Tint => {
                let color = values.color.get_or_insert_with(Default::default);
                match self {
                    AdjustmentField::Saturation => color.saturation = value,
                    AdjustmentField::Vibrancy => color.vibrancy = value,
                    AdjustmentField::Temperature => color.temperature = value,
                    _ => color.tint = value,
                }
                EditParams {
                    layer_idx,
                    op: "color".into(),
                    saturation: Some(color.saturation),
                    vibrancy: Some(color.vibrancy),
                    temperature: Some(color.temperature),
                    tint: Some(color.tint),
                    ..Default::default()
                }
            }
        }
    }
}
