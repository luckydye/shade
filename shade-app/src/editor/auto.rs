//! Auto edit: the average look of the user's edit history, with the exposure
//! adapted to the picture.

use shade_lib::document::{Document, Edit, Preset};
use shade_lib::{
    from_acescct_f32, AdjustmentOp, ColorParams, ColorSpace, CurveControlPoint, CurveParams,
    DenoiseMode, DenoiseParams, FloatImage, HslParams, Layer, ToneParams, VignetteParams,
};

use super::EditorState;

/// Average exposure of the global tone layers in the edit history, in stops.
const BASE_EXPOSURE: f32 = 1.35;
/// Mean sRGB luminance of the pictures in the edit history.
const REFERENCE_LUMA: f32 = 0.48;
/// How far one unit of luminance moves the exposure, fitted to the history.
const LUMA_SLOPE: f32 = 1.08;
const MIN_EXPOSURE: f32 = 0.3;
const MAX_EXPOSURE: f32 = 2.2;

/// Samples of the averaged history curve: `(input, output)` in `0..=255` and
/// `0..=1`. The average curve is gentle and fades the highlights slightly.
const CURVE: [(f32, f32); 5] = [
    (0.0, 0.0),
    (64.0, 0.2225),
    (128.0, 0.5006),
    (192.0, 0.6791),
    (255.0, 0.9708),
];

/// The average look applied to `image`, with exposure lifted to the history's
/// usual brightness and pulled back on already bright pictures.
pub fn auto_edit_preset(image: &FloatImage) -> crate::Result<Preset> {
    let luma = mean_srgb_luma(image);
    let exposure = (BASE_EXPOSURE + (REFERENCE_LUMA - luma) * LUMA_SLOPE)
        .clamp(MIN_EXPOSURE, MAX_EXPOSURE);
    let ops = vec![
        AdjustmentOp::Tone(ToneParams {
            exposure,
            gamma: 1.09,
            whites: -0.02,
            ..ToneParams::NEUTRAL
        }),
        AdjustmentOp::Color(ColorParams {
            temperature: 0.33,
            tint: 0.03,
            ..ColorParams::NEUTRAL
        }),
        AdjustmentOp::Curves(CurveParams {
            control_points: CURVE
                .iter()
                .map(|&(x, y)| CurveControlPoint { x, y })
                .collect(),
        }),
        AdjustmentOp::Hsl(HslParams {
            green_hue: 0.04,
            green_sat: -0.025,
            ..HslParams::default()
        }),
        AdjustmentOp::Vignette(VignetteParams {
            amount: 0.03,
            ..VignetteParams::default()
        }),
        AdjustmentOp::Denoise(DenoiseParams {
            chroma_strength: 0.13,
            mode: DenoiseMode::Bilateral,
            ..DenoiseParams::default()
        }),
    ];
    // A scratch document builds the preset through the normal edit path.
    let mut doc = Document::with_base_image(1, 1, 1);
    doc.apply(Edit::AddAdjustmentLayer { ops })
        .map_err(crate::Error::from)?;
    Ok(Preset::from_edit_data(doc.edit_data()))
}

/// Mean Rec.709 luminance of `image` in sRGB, sampled for speed.
fn mean_srgb_luma(image: &FloatImage) -> f32 {
    let width = image.width as usize;
    let height = image.height as usize;
    let pixels: &[f32] = &image.pixels;
    let step = (((width * height) as f64 / 65_536.0).sqrt().ceil() as usize).max(1);
    let mut samples = Vec::with_capacity(((width / step) + 1) * ((height / step) + 1) * 4);
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let offset = (y * width + x) * 4;
            let pixel = &pixels[offset..offset + 4];
            if pixel[3] <= 0.0 {
                continue;
            }
            samples.extend_from_slice(pixel);
        }
    }
    if samples.is_empty() {
        return REFERENCE_LUMA;
    }
    from_acescct_f32(&mut samples, &ColorSpace::Srgb);
    let luma = samples
        .chunks_exact(4)
        .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
        .sum::<f32>()
        / (samples.len() / 4) as f32;
    luma.clamp(0.0, 1.0)
}

impl EditorState {
    /// Replace the open document's edits with the average look, with exposure
    /// adapted to the base image. `Ok` holds the mask restore errors.
    pub fn auto_edit(&mut self) -> crate::Result<Vec<String>> {
        let texture_id = self
            .doc
            .stack()
            .layers()
            .iter()
            .find_map(|entry| match &entry.layer {
                Layer::Image {
                    texture_id,
                    asset: None,
                    ..
                } => Some(*texture_id),
                _ => None,
            })
            .ok_or("no base image")?;
        let preset = {
            let image = self
                .image_sources
                .get(&texture_id)
                .ok_or("base image pixels are not loaded")?;
            auto_edit_preset(image)?
        };
        self.apply_preset(preset)
    }
}
