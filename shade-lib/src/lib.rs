//! Shade's image editing core: a layer document ([`LayerStack`]) and a GPU
//! [`Renderer`] for it.
//!
//! - **Document**: [`LayerStack`] holds [`Layer`]s — images, adjustment layers
//!   ([`AdjustmentOp`]), text and groups — with masks, blend modes and an
//!   output [`Frame`]. Hosts read it; [`document::Document`] changes it
//!   through [`document::Edit`]s, with undo, and saves it as
//!   [`document::EditData`].
//! - **Pixels**: [`FloatImage`] is RGBA `f32` in the ACEScct working space.
//!   Convert with [`to_acescct_f32`] / [`from_acescct_f32`].
//! - **Rendering**: [`Renderer::render`] renders a [`RenderRequest`]: a region
//!   of the canvas, at an output size and quality, in an [`OutputFormat`].
//!   The renderer keeps the sources it uploaded, so rendering the same
//!   sources again (an interactive preview) uploads only what changed. Hosts
//!   that run wgpu themselves create it on their device
//!   ([`Renderer::with_device`]) and take textures
//!   ([`Renderer::render_to_texture`]) instead of pixels.
//!
//! `examples/embed.rs` walks through decoding, editing with undo, rendering,
//! and saving and reloading the edits.
//!
//! ```no_run
//! use libshade::document::{Document, Edit};
//! use libshade::{
//!     to_acescct_f32, AdjustmentOp, ColorSpace, FloatImage, RenderRequest, Renderer,
//!     ToneParams,
//! };
//! use std::collections::HashMap;
//!
//! # async fn run(mut pixels: Vec<f32>, width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
//! // `pixels`: decoded RGBA f32 in sRGB.
//! to_acescct_f32(&mut pixels, &ColorSpace::Srgb);
//! let image = FloatImage { pixels: pixels.into(), width, height };
//!
//! let mut doc = Document::with_base_image(1, width, height);
//! doc.apply(Edit::AddAdjustmentLayer {
//!     ops: vec![AdjustmentOp::Tone(ToneParams {
//!         exposure: 0.5,
//!         ..ToneParams::NEUTRAL
//!     })],
//! })?;
//!
//! let renderer = Renderer::new().await?;
//! let sources = HashMap::from([(1, image)]);
//! let srgb_rgba8 = renderer
//!     .render(doc.stack(), &sources, &RenderRequest::full(width, height))
//!     .await?
//!     .pixels;
//! # Ok(())
//! # }
//! ```

extern crate self as libshade;

pub mod color;
#[cfg(feature = "gpu")]
mod color_transform;
#[cfg(feature = "gpu")]
mod composite;
#[cfg(feature = "gpu")]
mod context;
pub mod crop;
pub mod curve;
#[cfg(feature = "gpu")]
mod denoise;
pub mod document;
pub mod error;
pub mod geometry;
#[cfg(feature = "gpu")]
mod pipeline;
#[cfg(feature = "gpu")]
mod pipelines;
mod preview;
#[cfg(feature = "gpu")]
mod preview_encode;
#[cfg(feature = "gpu")]
mod renderer;
#[cfg(feature = "gpu")]
mod sharpen2;
mod text;
#[cfg(feature = "gpu")]
mod text_buffer;
mod text_layout;
#[cfg(feature = "gpu")]
mod text_outline;
#[cfg(feature = "gpu")]
mod text_pipeline;
#[cfg(feature = "gpu")]
mod texture_cache;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "gpu")]
/// Format of the working textures. f32, so an unedited image renders 8-bit
/// exact; f16 lost up to 3 codes in saturated highlights.
pub(crate) const INTERNAL_TEXTURE_FORMAT: wgpu::TextureFormat =
    wgpu::TextureFormat::Rgba32Float;
#[cfg(feature = "gpu")]
pub(crate) const WORK_TEXTURE_USAGE: wgpu::TextureUsages =
    wgpu::TextureUsages::TEXTURE_BINDING
        .union(wgpu::TextureUsages::STORAGE_BINDING)
        .union(wgpu::TextureUsages::COPY_SRC)
        .union(wgpu::TextureUsages::COPY_DST)
        .union(wgpu::TextureUsages::RENDER_ATTACHMENT);

pub use color::{
    from_acescct_f32, from_linear_srgb_f32, quantize_rgba_f32, to_acescct_f32,
    to_linear_srgb_f32,
};
#[cfg(feature = "gpu")]
pub(crate) use context::GpuContext;
pub use error::Error;
#[cfg(feature = "gpu")]
/// The wgpu version [`Renderer::with_device`] and
/// [`Renderer::render_to_texture`] use.
pub use wgpu;
#[cfg(feature = "gpu")]
pub(crate) use pipeline::TonePipeline;
pub use preview::{
    OutputFormat, PixelRect, PreviewQuality, Region, RenderOutput, RenderRequest,
};
#[cfg(feature = "gpu")]
pub use renderer::{Renderer, RendererMemoryStats};
#[cfg(not(target_arch = "wasm32"))]
pub use text::DEFAULT_FONT_BYTES;
pub use text::{
    FontEntry, FontId, TextAlign, TextAnchor, TextContent, TextSpan, TextStyle,
    DEFAULT_FONT_FAMILY, FALLBACK_FONT_BYTES, FALLBACK_FONT_FAMILY,
};
pub use text_layout::{
    compute_text_aabb, layout_text, PlacedGlyph, TextBounds, TextLayoutEngine,
};
#[cfg(feature = "gpu")]
pub(crate) use text_outline::{outline_glyph, DEFAULT_BANDS_PER_AXIS};
#[cfg(feature = "gpu")]
pub(crate) use text_buffer::GlyphBufferLayout;

/// JavaScript `Math.round`: rounds half towards +infinity (`-0.5 -> 0`),
/// unlike `f64::round` which rounds half away from zero.
pub fn js_round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// Tone adjustment parameters, applied in the ACEScct log working space.
///
/// Use [`ToneParams::NEUTRAL`] (or `Default::default()`) as a starting point
/// and override only the fields you want to change.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToneParams {
    /// Exposure shift in EV stops (`-5.0..=5.0`, neutral `0.0`).
    /// Each stop shifts ACEScct values by `1 / 17.52`.
    pub exposure: f32,
    /// Contrast around 18% mid-grey (`-1.0..=1.0`, neutral `0.0`).
    pub contrast: f32,
    /// Additive shadow-floor offset below mid-grey (`-0.1..=0.1`, neutral `0.0`).
    pub blacks: f32,
    /// Additive highlight-ceiling offset above mid-grey (`-0.1..=0.1`, neutral `0.0`).
    pub whites: f32,
    /// Highlight compression in EV stops (`-1.0..=1.0`, neutral `0.0`; positive pulls highlights down).
    pub highlights: f32,
    /// Shadow lift in EV stops (`-1.0..=1.0`, neutral `0.0`; positive lifts shadows).
    pub shadows: f32,
    /// Mid-grey-pivoted gamma exponent (`0.0..=2.0`, neutral `1.0`).
    pub gamma: f32,
}

impl ToneParams {
    /// The parameters that change nothing.
    pub const NEUTRAL: Self = Self {
        exposure: 0.0,
        contrast: 0.0,
        blacks: 0.0,
        whites: 0.0,
        highlights: 0.0,
        shadows: 0.0,
        gamma: 1.0,
    };

    /// Whether applying these would leave every pixel alone.
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
}

impl Default for ToneParams {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// Color adjustment parameters.
///
/// Saturation is a multiplier and the rest are signed offsets, so the value that
/// changes nothing is [`ColorParams::NEUTRAL`] and not a zeroed struct. `Default`
/// returns the neutral parameters for that reason.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorParams {
    /// Global saturation multiplier (`0.0..=2.0`, neutral `1.0`, `0.0` = greyscale).
    pub saturation: f32,
    /// Vibrancy boost weighted toward less-saturated pixels (`-1.0..=1.0`, neutral `0.0`).
    pub vibrancy: f32,
    /// White-balance blue/amber shift (`-1.0..=1.0`, neutral `0.0`; positive is warmer).
    pub temperature: f32,
    /// White-balance green/magenta shift (`-1.0..=1.0`, neutral `0.0`; positive is magenta).
    pub tint: f32,
    /// Shadows color wheel.
    pub lift: ColorWheel,
    /// Midtones color wheel.
    pub gamma: ColorWheel,
    /// Highlights color wheel.
    pub gain: ColorWheel,
}

/// One tonal zone's color wheel: a color balance puck plus exposure and
/// saturation, applied weighted by the zone (shadows / midtones / highlights).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorWheel {
    /// Puck X in vectorscope coordinates (`+Cb`, `-1.0..=1.0` unit disk, neutral `0.0`).
    pub x: f32,
    /// Puck Y in vectorscope coordinates (`-Cr`, `-1.0..=1.0` unit disk, neutral `0.0`).
    pub y: f32,
    /// Zone exposure offset in EV stops (`-2.0..=2.0`, neutral `0.0`).
    pub exposure: f32,
    /// Zone saturation multiplier (`0.0..=2.0`, neutral `1.0`).
    pub saturation: f32,
}

impl ColorWheel {
    /// The wheel that changes nothing: centred puck, no exposure, unit saturation.
    pub const NEUTRAL: Self = Self {
        x: 0.0,
        y: 0.0,
        exposure: 0.0,
        saturation: 1.0,
    };
}

impl Default for ColorWheel {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

impl ColorParams {
    /// The parameters that leave every pixel alone.
    pub const NEUTRAL: Self = Self {
        saturation: 1.0,
        vibrancy: 0.0,
        temperature: 0.0,
        tint: 0.0,
        lift: ColorWheel::NEUTRAL,
        gamma: ColorWheel::NEUTRAL,
        gain: ColorWheel::NEUTRAL,
    };

    /// Whether applying these would leave every pixel alone.
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
}

impl Default for ColorParams {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// Vignette parameters.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VignetteParams {
    /// Darkening strength (`0.0..=1.0`, default `0.0`; `1.0` = full black corners).
    pub amount: f32,
    /// Radial falloff midpoint in normalized image coordinates (`0.0..=1.0`, default `0.5`).
    pub midpoint: f32,
    /// Falloff softness (`0.0..=1.0`, default `0.2`).
    pub feather: f32,
    /// Aspect ratio of the vignette (`1.0` = circular, `< 1.0` = elliptical, default `1.0`).
    pub roundness: f32,
}

impl Default for VignetteParams {
    fn default() -> Self {
        Self {
            amount: 0.0,
            midpoint: 0.5,
            feather: 0.2,
            roundness: 1.0,
        }
    }
}

/// Unsharp-mask sharpen parameters.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SharpenParams {
    /// Sharpening strength (`0.0..=1.0`, default `0.0`).
    pub amount: f32,
    /// Minimum edge magnitude before sharpening engages (`0.0..=1.0`, default `0.0`).
    pub threshold: f32,
}

/// Film grain parameters (per-channel Perlin gradient noise).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GrainParams {
    /// Grain intensity (`0.0..=1.0`, default `0.0`).
    pub amount: f32,
    /// Grain particle size in image pixels (`1.0..=8.0`, default `1.0`).
    pub size: f32,
    /// Tonal rolloff weighting (`0.0..=1.0`, default `0.5`; higher concentrates grain in midtones).
    pub roughness: f32,
    /// Noise seed (arbitrary `f32` bit-cast into the hash, default `0.0`).
    pub seed: f32,
}

impl Default for GrainParams {
    fn default() -> Self {
        Self {
            amount: 0.0,
            size: 1.0,
            roughness: 0.5,
            seed: 0.0,
        }
    }
}

/// Highlight glow / film halation parameters.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GlowParams {
    /// Bloom intensity and spread (`0.0..=1.0`, default `0.0`).
    pub amount: f32,
}

/// A curve control point: `x` in `0..=255`, `y` in the curve's output range.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurveControlPoint {
    pub x: f32,
    pub y: f32,
}

pub use curve::CurveRange;

/// A curve through control points (x in 0..=255). Missing endpoints are
/// implied, so no points is the identity curve.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CurveParams {
    pub control_points: Vec<CurveControlPoint>,
}

impl CurveParams {
    /// Whether the curve leaves values unchanged (no control points).
    pub fn is_identity(&self) -> bool {
        self.control_points.is_empty()
    }

    /// The 256-entry lookup table of this curve in `range`.
    pub fn lut(&self, range: CurveRange) -> Vec<f32> {
        build_curve_lut_from_points(&self.control_points, range)
    }
}

/// Curve LUT in `range`; the math lives in [`curve`].
pub fn build_curve_lut_from_points(
    points: &[CurveControlPoint],
    range: CurveRange,
) -> Vec<f32> {
    let points: Vec<_> = points
        .iter()
        .map(|p| curve::ControlPoint {
            x: p.x as f64,
            y: p.y as f64,
        })
        .collect();
    curve::build_lut(&points, range)
        .iter()
        .map(|&v| v as f32)
        .collect()
}

/// Denoiser parameters.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DenoiseParams {
    /// Luminance noise reduction strength (0.0 = off, 1.0 = maximum).
    pub luma_strength: f32,
    /// Chroma (colour) noise reduction strength (0.0 = off, 1.0 = maximum).
    pub chroma_strength: f32,
    pub mode: DenoiseMode,
}

/// Denoising algorithm. Saved as its number: 0 bilateral, 1 NLM.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub enum DenoiseMode {
    /// Fast joint bilateral filter, for interactive previews.
    #[default]
    Bilateral,
    /// Non-local means with shared-memory tile caching: higher quality, for
    /// export.
    NonLocalMeans,
}

impl TryFrom<u32> for DenoiseMode {
    type Error = String;

    fn try_from(mode: u32) -> std::result::Result<Self, String> {
        match mode {
            0 => Ok(Self::Bilateral),
            1 => Ok(Self::NonLocalMeans),
            other => Err(format!("unknown denoise mode {other}")),
        }
    }
}

impl From<DenoiseMode> for u32 {
    fn from(mode: DenoiseMode) -> u32 {
        match mode {
            DenoiseMode::Bilateral => 0,
            DenoiseMode::NonLocalMeans => 1,
        }
    }
}

/// Per-color HSL adjustment parameters for red, green, and blue ranges.
///
/// Every field is in `-1.0..=1.0` with neutral `0.0`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct HslParams {
    /// Hue shift for reds (`-1.0..=1.0`, scaled to ±180° in the shader).
    pub red_hue: f32,
    /// Saturation offset for reds (`-1.0..=1.0`, neutral `0.0`).
    pub red_sat: f32,
    /// Luminance offset for reds (`-1.0..=1.0`, neutral `0.0`).
    pub red_lum: f32,
    /// Hue shift for greens (`-1.0..=1.0`, scaled to ±180° in the shader).
    pub green_hue: f32,
    /// Saturation offset for greens (`-1.0..=1.0`, neutral `0.0`).
    pub green_sat: f32,
    /// Luminance offset for greens (`-1.0..=1.0`, neutral `0.0`).
    pub green_lum: f32,
    /// Hue shift for blues (`-1.0..=1.0`, scaled to ±180° in the shader).
    pub blue_hue: f32,
    /// Saturation offset for blues (`-1.0..=1.0`, neutral `0.0`).
    pub blue_sat: f32,
    /// Luminance offset for blues (`-1.0..=1.0`, neutral `0.0`).
    pub blue_lum: f32,
}

/// Adjustment operations that can be applied to a layer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AdjustmentOp {
    Tone(ToneParams),
    /// Tone curve, applied to each channel.
    Curves(CurveParams),
    /// Luminosity–saturation curve: a saturation multiplier by luminosity.
    LsCurve(CurveParams),
    Color(ColorParams),
    Vignette(VignetteParams),
    Sharpen(SharpenParams),
    Grain(GrainParams),
    Glow(GlowParams),
    Hsl(HslParams),
    Denoise(DenoiseParams),
}

/// A unique identifier for a texture resource.
pub type TextureId = u64;

/// RGBA image, `f32` per channel, in the ACEScct working space (straight
/// alpha). Convert decoded pixels with [`to_acescct_f32`].
#[derive(Clone, Debug)]
pub struct FloatImage {
    /// `width * height * 4` samples, row-major.
    pub pixels: Arc<[f32]>,
    pub width: u32,
    pub height: u32,
}

impl FloatImage {
    /// A `width`×`height` image from 8-bit sRGB RGBA pixels (straight alpha),
    /// e.g. a decoded PNG or JPEG.
    pub fn from_srgb8_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self, Error> {
        Self::from_srgb8(width, height, rgba, [0, 1, 2, 3])
    }

    /// A `width`×`height` image from 8-bit sRGB BGRA pixels (straight alpha),
    /// e.g. a captured screen or video frame.
    pub fn from_srgb8_bgra(width: u32, height: u32, bgra: &[u8]) -> Result<Self, Error> {
        Self::from_srgb8(width, height, bgra, [2, 1, 0, 3])
    }

    /// `order` gives the byte of red, green, blue and alpha in each pixel.
    fn from_srgb8(width: u32, height: u32, bytes: &[u8], order: [usize; 4]) -> Result<Self, Error> {
        let expected = width as usize * height as usize * 4;
        if bytes.len() != expected {
            return Err(Error::InvalidImage(format!(
                "{} bytes for a {width}x{height} 8-bit image, expected {expected}",
                bytes.len()
            )));
        }
        let linear = color::linear_srgb_lut_u8();
        let mut pixels: Vec<f32> = bytes
            .chunks_exact(4)
            .flat_map(|pixel| {
                let [r, g, b, a] = order.map(|i| pixel[i]);
                [
                    linear[usize::from(r)],
                    linear[usize::from(g)],
                    linear[usize::from(b)],
                    f32::from(a) / 255.0,
                ]
            })
            .collect();
        to_acescct_f32(&mut pixels, &ColorSpace::LinearSrgb);
        Ok(Self {
            pixels: pixels.into(),
            width,
            height,
        })
    }
}

/// A unique identifier for a mask resource.
pub type MaskId = u64;

pub(crate) mod base64_serde {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD
            .decode(&s)
            .map_err(serde::de::Error::custom)
    }
}

/// Parameters that define how a mask was generated.
/// For gradient masks, stored so the UI can draw interactive handles.
/// For brush masks, stores the encoded mask for persistence.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum MaskParams {
    Linear {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
    Radial {
        cx: f32,
        cy: f32,
        radius: f32,
    },
    Brush {
        width: u32,
        height: u32,
        /// The mask as a lossless 8-bit grayscale PNG ([`MaskData::encode_png`]).
        /// Empty while editing: the live pixels are in [`LayerStack::masks`].
        #[serde(with = "base64_serde")]
        pixels: Vec<u8>,
    },
    /// A raster mask selected from the image content by the subject segmenter.
    /// Always self-contained: it is created in one shot, never painted on.
    Subject {
        width: u32,
        height: u32,
        /// The mask as a lossless 8-bit grayscale PNG ([`MaskData::encode_png`]).
        #[serde(with = "base64_serde")]
        pixels: Vec<u8>,
    },
}

/// R8 mask data (one byte per pixel, 0=transparent, 255=opaque).
/// Stored as Rgba8 internally but only the R channel is used.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaskData {
    pub width: u32,
    pub height: u32,
    /// R8 data (one byte per pixel, 0=transparent, 255=opaque)
    pub pixels: Arc<[u8]>,
}

impl MaskData {
    /// A fully opaque mask: the layer applies everywhere.
    pub fn new_full(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![255u8; (width * height) as usize].into(),
        }
    }

    /// A fully transparent mask: the layer applies nowhere.
    pub fn new_empty(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u8; (width * height) as usize].into(),
        }
    }

    /// Wrap a tightly packed R8 buffer (one alpha byte per pixel).
    pub fn from_r8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, Error> {
        let expected = (width as usize) * (height as usize);
        if pixels.len() != expected {
            return Err(Error::InvalidMask(format!(
                "mask buffer is {} bytes, expected {expected} for {width}x{height}",
                pixels.len()
            )));
        }
        Ok(Self {
            width,
            height,
            pixels: pixels.into(),
        })
    }

    /// Fill with a linear gradient from (x1,y1) to (x2,y2).
    /// Pixels before the start line are 0, after the end line are 255.
    pub fn fill_linear_gradient(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        let dx = x2 - x1;
        let dy = y2 - y1;
        let len_sq = dx * dx + dy * dy;
        assert!(len_sq > 0.0, "gradient start and end must differ");
        let pixels = Arc::make_mut(&mut self.pixels);
        for row in 0..self.height {
            for col in 0..self.width {
                let px = col as f32 + 0.5;
                let py = row as f32 + 0.5;
                let t = ((px - x1) * dx + (py - y1) * dy) / len_sq;
                let t = t.clamp(0.0, 1.0);
                pixels[(row * self.width + col) as usize] = (t * 255.0) as u8;
            }
        }
    }

    /// Fill with a radial gradient centered at (cx,cy) with given radius.
    /// Center is 255, edge (at radius) is 0.
    pub fn fill_radial_gradient(&mut self, cx: f32, cy: f32, radius: f32) {
        assert!(radius > 0.0, "gradient radius must be positive");
        let pixels = Arc::make_mut(&mut self.pixels);
        for row in 0..self.height {
            for col in 0..self.width {
                let px = col as f32 + 0.5;
                let py = row as f32 + 0.5;
                let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
                let t = (1.0 - dist / radius).clamp(0.0, 1.0);
                pixels[(row * self.width + col) as usize] = (t * 255.0) as u8;
            }
        }
    }

    /// Stamp a soft circular brush at (cx, cy) with given radius and softness.
    /// softness=0 → hard edge; softness=1 → smooth cosine falloff to edge.
    /// Pixels are set to the maximum of their current value and the brush alpha.
    /// erase=false → max-blend (paint); erase=true → min-blend (erase).
    pub fn stamp_brush(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        softness: f32,
        erase: bool,
    ) {
        assert!(radius > 0.0, "brush radius must be positive");
        let r_ceil = radius.ceil() as i32;
        let w = self.width as i32;
        let h = self.height as i32;
        let col_min = (cx as i32 - r_ceil).max(0);
        let col_max = (cx as i32 + r_ceil).min(w - 1);
        let row_min = (cy as i32 - r_ceil).max(0);
        let row_max = (cy as i32 + r_ceil).min(h - 1);
        let radius_sq = radius * radius;
        let hard_edge = 1.0 - softness.clamp(0.0, 1.0);
        let hard_radius = radius * hard_edge;
        let hard_radius_sq = hard_radius * hard_radius;
        let soft_span = (radius - hard_radius).max(f32::EPSILON);
        let pixels = Arc::make_mut(&mut self.pixels);
        for row in row_min..=row_max {
            let row_offset = (row * w) as usize;
            for col in col_min..=col_max {
                let dx = col as f32 + 0.5 - cx;
                let dy = row as f32 + 0.5 - cy;
                let dist_sq = dx * dx + dy * dy;
                if dist_sq > radius_sq {
                    continue;
                }
                let alpha = if dist_sq <= hard_radius_sq {
                    1.0_f32
                } else {
                    let dist = dist_sq.sqrt();
                    let s = (dist - hard_radius) / soft_span;
                    0.5 * (1.0 + (std::f32::consts::PI * s).cos())
                };
                let idx = row_offset + col as usize;
                if erase {
                    let floor = ((1.0 - alpha) * 255.0) as u8;
                    pixels[idx] = pixels[idx].min(floor);
                } else {
                    pixels[idx] = pixels[idx].max((alpha * 255.0) as u8);
                }
            }
        }
    }

    /// Lossless 8-bit grayscale PNG of the mask: masks are mostly flat, so
    /// this is orders of magnitude smaller than the raw pixels.
    pub fn encode_png(&self) -> Vec<u8> {
        use image::ImageEncoder;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new_with_quality(
            &mut png,
            image::codecs::png::CompressionType::Default,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(
            &self.pixels,
            self.width,
            self.height,
            image::ExtendedColorType::L8,
        )
        .expect("encoding a mask as PNG into memory cannot fail");
        png
    }

    /// Decode a mask written by [`Self::encode_png`]; errors unless it is an
    /// 8-bit grayscale PNG of `width` × `height`.
    pub fn decode_png(png: &[u8], width: u32, height: u32) -> Result<Self, Error> {
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .map_err(|e| Error::InvalidMask(format!("not a PNG: {e}")))?;
        let image::DynamicImage::ImageLuma8(gray) = image else {
            return Err(Error::InvalidMask("PNG is not 8-bit grayscale".into()));
        };
        if gray.dimensions() != (width, height) {
            return Err(Error::InvalidMask(format!(
                "PNG is {}x{}, expected {width}x{height}",
                gray.width(),
                gray.height()
            )));
        }
        Ok(Self {
            width,
            height,
            pixels: gray.into_raw().into(),
        })
    }

    /// Returns a downscaled copy of the mask, fitting within max_w × max_h
    /// using nearest-neighbour sampling.
    pub fn get_thumbnail(&self, max_w: u32, max_h: u32) -> (Vec<u8>, u32, u32) {
        let scale = (max_w as f32 / self.width as f32)
            .min(max_h as f32 / self.height as f32)
            .min(1.0);
        let tw = ((self.width as f32 * scale).round() as u32).max(1);
        let th = ((self.height as f32 * scale).round() as u32).max(1);
        let mut out = vec![0u8; (tw * th) as usize];
        for ty in 0..th {
            for tx in 0..tw {
                let sx = (tx as f32 / tw as f32 * self.width as f32) as u32;
                let sy = (ty as f32 / th as f32 * self.height as f32) as u32;
                out[(ty * tw + tx) as usize] =
                    self.pixels[(sy * self.width + sx) as usize];
            }
        }
        (out, tw, th)
    }
}

/// An affine transform (identity by default).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AffineTransform {
    pub tx: f32,
    pub ty: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
}

impl AffineTransform {
    /// An identity transform: no translation or rotation, unit scale.
    pub fn identity() -> Self {
        Self {
            tx: 0.0,
            ty: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
        }
    }
}

/// The axis-aligned output region of a document, in source-image pixel
/// coordinates. May extend beyond the source image bounds (negative origin or
/// dimensions exceeding the canvas), in which case the area outside the source
/// is rendered transparent ("expand canvas").
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Artboard background color as UI-space encoded sRGB RGBA in 0..=1.
/// `None` means transparent, preserving legacy documents.
pub type ArtboardBackgroundColor = [f32; 4];

/// A layer in the edit stack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Layer {
    Image {
        texture_id: TextureId,
        transform: AffineTransform,
        /// Content hash of an added image layer's encoded file, stored with the
        /// edit (the library's `edit_assets`). `None` for the document's base
        /// image, which reloads from its own source.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asset: Option<String>,
    },
    Adjustment {
        ops: Vec<AdjustmentOp>,
    },
    /// A declarative text layer rasterized at render time.
    /// `style.font_id` must reference an entry in [`LayerStack::fonts`].
    Text {
        content: TextContent,
        style: TextStyle,
        transform: AffineTransform,
    },
    /// Group header: renders nothing itself. Its members are the contiguous
    /// `grouped` entries directly below it; hiding it hides them.
    Group {
        collapsed: bool,
    },
}

impl Layer {
    /// The document's base image: an image layer without an edit asset.
    pub fn is_base_image(&self) -> bool {
        matches!(self, Layer::Image { asset: None, .. })
    }
}

/// Blend modes for layer compositing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BlendMode {
    #[default]
    Normal, // 0
    Multiply,   // 1
    Screen,     // 2
    Overlay,    // 3
    SoftLight,  // 4
    Luminosity, // 5
}

impl BlendMode {
    /// Convert blend mode to the u32 value used in the composite shader.
    pub fn to_u32(self) -> u32 {
        match self {
            BlendMode::Normal => 0,
            BlendMode::Multiply => 1,
            BlendMode::Screen => 2,
            BlendMode::Overlay => 3,
            BlendMode::SoftLight => 4,
            BlendMode::Luminosity => 5,
        }
    }
}

/// Precision level for layer rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LayerPrecision {
    #[default]
    Half,
    Full,
}

/// Stable identity of a layer. Unlike its index it survives edits, moves and
/// saving; unique within a [`LayerStack`].
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct LayerId(pub u64);

/// A layer entry in the edit graph with compositing metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerEntry {
    /// Stable id; 0 (old saves) gets a fresh one from
    /// `LayerStack::assign_layer_ids`.
    pub id: LayerId,
    pub layer: Layer,
    pub name: Option<String>,
    pub precision: LayerPrecision,
    pub blend_mode: BlendMode,
    pub opacity: f32,
    pub mask: Option<MaskId>,
    /// Invert the effective mask: sample `1 - mask` when compositing. Lives on
    /// the layer, so replacing the mask content keeps the inversion.
    pub mask_inverted: bool,
    pub visible: bool,
    /// Member of the nearest [`Layer::Group`] above it.
    pub grouped: bool,
}

impl LayerEntry {
    /// A visible, unmasked, ungrouped `layer` at full opacity.
    pub fn new(id: LayerId, layer: Layer) -> Self {
        Self {
            id,
            layer,
            name: None,
            precision: LayerPrecision::Half,
            blend_mode: BlendMode::Normal,
            opacity: 1.0,
            mask: None,
            mask_inverted: false,
            visible: true,
            grouped: false,
        }
    }
}

/// Smallest deterministic [`FontId`]. Font ids are stored as JavaScript numbers
/// on the web, so they must stay below 2^53; keeping a floor avoids legacy
/// single-digit ids while leaving a wide deterministic hash range.
pub const MIN_DETERMINISTIC_FONT_ID: FontId = 1024;
const JS_SAFE_INTEGER_LIMIT: FontId = 1u64 << 53;

fn normalized_font_id_name(family: &str) -> String {
    let normalized = family.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        "font".to_string()
    } else {
        normalized.to_lowercase()
    }
}

/// Deterministic, JavaScript-safe id for a font family/name. The UI derives
/// uploaded font families from filenames, so this makes the id stable across
/// reloads and independent of registration order for both bundled and uploaded
/// fonts.
pub fn font_id_for_family(family: &str) -> FontId {
    let range = JS_SAFE_INTEGER_LIMIT - MIN_DETERMINISTIC_FONT_ID;
    MIN_DETERMINISTIC_FONT_ID
        + (text::fnv1a_64(normalized_font_id_name(family).as_bytes()) % range)
}

/// An ordered stack of layers with mask storage and a generation counter.
///
/// Hosts read it through accessors and change it only through
/// [`document::Document`], which keeps layer ids, masks and the generation
/// consistent.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LayerStack {
    pub(crate) layers: Vec<LayerEntry>,
    pub(crate) masks: HashMap<MaskId, MaskData>,
    pub(crate) mask_params: HashMap<MaskId, MaskParams>,
    next_mask_id: u64,
    /// The output region (crop / canvas bounds) in source-image coordinates.
    /// `None` means the full source image.
    pub(crate) frame: Option<Frame>,
    /// UI-space encoded sRGB RGBA fill behind all layers. `None` is transparent.
    pub(crate) background_color: Option<ArtboardBackgroundColor>,
    pub(crate) generation: u64,
    /// Fonts referenced by `Layer::Text` entries.
    pub(crate) fonts: HashMap<FontId, FontEntry>,
    /// The last [`LayerId`] handed out.
    next_layer_id: u64,
}

impl LayerStack {
    /// An empty stack.
    pub fn new() -> Self {
        Self::default()
    }

    /// The layers, bottom first.
    pub fn layers(&self) -> &[LayerEntry] {
        &self.layers
    }

    /// The mask pixels, by the id layers refer to them with.
    pub fn masks(&self) -> &HashMap<MaskId, MaskData> {
        &self.masks
    }

    /// How each mask was made, by mask id.
    pub fn mask_params(&self) -> &HashMap<MaskId, MaskParams> {
        &self.mask_params
    }

    /// The output region (crop / canvas bounds) in source-image coordinates.
    /// `None` is the full source image.
    pub fn frame(&self) -> Option<Frame> {
        self.frame
    }

    /// UI-space encoded sRGB RGBA fill behind all layers. `None` is
    /// transparent.
    pub fn background_color(&self) -> Option<ArtboardBackgroundColor> {
        self.background_color
    }

    /// Increases with every change, so hosts can tell a stack changed.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The registered fonts text layers refer to.
    pub fn fonts(&self) -> &HashMap<FontId, FontEntry> {
        &self.fonts
    }

    /// A copy that renders the full source image, ignoring the frame (e.g.
    /// while the frame is being edited).
    pub fn without_frame(&self) -> Self {
        Self {
            frame: None,
            ..self.clone()
        }
    }

    /// A copy with every adjustment layer hidden (a before / after view).
    /// Hidden rather than removed: indices and groups stay intact.
    pub fn with_adjustments_hidden(&self) -> Self {
        let mut stack = self.clone();
        for entry in &mut stack.layers {
            if matches!(entry.layer, Layer::Adjustment { .. }) {
                entry.visible = false;
            }
        }
        stack
    }

    /// A fresh id for a new layer of this stack.
    pub(crate) fn new_layer_id(&mut self) -> LayerId {
        self.next_layer_id += 1;
        LayerId(self.next_layer_id)
    }

    /// Index of layer `id`.
    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|entry| entry.id == id)
    }

    /// Give every layer without an id, or with one an earlier layer already
    /// has, a fresh id. Call after adding layers from elsewhere (a saved
    /// document, a preset).
    pub(crate) fn assign_layer_ids(&mut self) {
        let max = self.layers.iter().map(|entry| entry.id.0).max().unwrap_or(0);
        self.next_layer_id = self.next_layer_id.max(max);
        let mut seen = std::collections::HashSet::new();
        for i in 0..self.layers.len() {
            let id = self.layers[i].id;
            if id == LayerId(0) || !seen.insert(id) {
                self.layers[i].id = self.new_layer_id();
                seen.insert(self.layers[i].id);
            }
        }
    }

    fn push_layer(&mut self, layer: Layer, name: Option<String>) -> usize {
        let id = self.new_layer_id();
        self.layers.push(LayerEntry {
            name,
            ..LayerEntry::new(id, layer)
        });
        self.generation += 1;
        self.layers.len() - 1
    }

    /// Append an adjustment layer applying `ops` in order. Returns the layer index.
    pub(crate) fn add_adjustment_layer(&mut self, ops: Vec<AdjustmentOp>) -> usize {
        self.push_layer(Layer::Adjustment { ops }, None)
    }

    /// Append an image layer showing the source registered under `texture_id`.
    /// Returns the layer index.
    pub(crate) fn add_image_layer(&mut self, texture_id: TextureId) -> usize {
        let layer = Layer::Image {
            texture_id,
            transform: AffineTransform::identity(),
            asset: None,
        };
        self.push_layer(layer, None)
    }

    /// Add an image layer backed by edit asset `asset` on top of the stack.
    pub(crate) fn add_asset_image_layer(
        &mut self,
        texture_id: TextureId,
        asset: String,
        transform: AffineTransform,
        name: Option<String>,
    ) -> usize {
        let layer = Layer::Image {
            texture_id,
            transform,
            asset: Some(asset),
        };
        self.push_layer(layer, name)
    }

    /// The output region in source-image coordinates, resolving `None` to the
    /// full source image.
    pub fn frame_or_full(&self, canvas_width: u32, canvas_height: u32) -> Frame {
        self.frame.unwrap_or(Frame {
            x: 0.0,
            y: 0.0,
            width: canvas_width as f32,
            height: canvas_height as f32,
        })
    }

    /// Set the output region (crop / expanded canvas).
    pub(crate) fn set_frame(&mut self, frame: Frame) {
        self.frame = Some(frame);
        self.generation += 1;
    }

    /// Whether layer `idx` is a group header.
    pub fn is_group(&self, idx: usize) -> bool {
        matches!(self.layers[idx].layer, Layer::Group { .. })
    }

    /// Header index of the group layer `idx` belongs to.
    pub fn group_of(&self, idx: usize) -> Option<usize> {
        if !self.layers[idx].grouped {
            return None;
        }
        let header = (idx + 1..self.layers.len()).find(|&j| self.is_group(j));
        Some(header.expect("a grouped layer sits below its group header"))
    }

    /// Indices a move of `idx` carries along: the whole group (members and
    /// header) for a header, else just the layer.
    pub fn block(&self, idx: usize) -> std::ops::Range<usize> {
        if !self.is_group(idx) {
            return idx..idx + 1;
        }
        let mut start = idx;
        while start > 0 && self.layers[start - 1].grouped {
            start -= 1;
        }
        start..idx + 1
    }

    /// Whether group `header` renders in isolation. A group holding an image or
    /// text layer composites its members onto a transparent layer of its own,
    /// so the adjustments in it only touch the group's own pixels; the result
    /// then blends in with the header's opacity, blend mode and mask. A group
    /// of only adjustments passes through: they adjust everything below it,
    /// under the group's shared mask.
    pub fn isolates(&self, header: usize) -> bool {
        self.layers[self.block(header)]
            .iter()
            .any(|entry| matches!(entry.layer, Layer::Image { .. } | Layer::Text { .. }))
    }

    /// The isolated group layer `idx` renders inside, if any.
    pub fn isolated_group_of(&self, idx: usize) -> Option<usize> {
        self.group_of(idx).filter(|&header| self.isolates(header))
    }

    /// Whether layer `idx` contributes to the image: visible, inside a
    /// visible group (if any), and not a group header itself.
    pub fn renders(&self, idx: usize) -> bool {
        self.layers[idx].visible
            && !self.is_group(idx)
            && self.group_of(idx).is_none_or(|header| self.layers[header].visible)
    }

    /// Set the fill behind all layers (`None` is transparent). Components are
    /// clamped to `0..=1`.
    pub(crate) fn set_background_color(&mut self, color: Option<ArtboardBackgroundColor>) {
        self.background_color = color.map(|rgba| {
            [
                clamp_finite_unit(rgba[0]),
                clamp_finite_unit(rgba[1]),
                clamp_finite_unit(rgba[2]),
                clamp_finite_unit(rgba[3]),
            ]
        });
        self.generation += 1;
    }

    /// Add a text layer referencing a font already registered via [`Self::add_font`].
    /// Returns the layer index.
    pub(crate) fn add_text_layer(&mut self, content: TextContent, style: TextStyle) -> usize {
        let layer = Layer::Text {
            content,
            style,
            transform: AffineTransform::default(),
        };
        self.push_layer(layer, None)
    }

    /// Register the always-embedded fallback font (Inter) if absent, mark it a
    /// system font, and return its [`FontId`]. Idempotent. This is the
    /// guaranteed-render target when a `Layer::Text` references a font the user
    /// hasn't uploaded (or that hasn't finished loading), so something always
    /// renders. It is the preferred default only until a richer one (Noto) is
    /// registered.
    pub(crate) fn ensure_fallback_font(&mut self) -> FontId {
        let mut entry = FontEntry::new(
            text::FALLBACK_FONT_FAMILY,
            text::FALLBACK_FONT_BYTES.to_vec(),
        );
        entry.system = true;
        self.insert_font_entry(entry)
    }

    /// Register a bundled/platform system font (e.g. the embedded Noto on native
    /// or the runtime-fetched Noto on web), mark it a system font, and return its
    /// deterministic [`FontId`]. The default font is Noto when present,
    /// otherwise Inter.
    pub(crate) fn register_system_font(
        &mut self,
        family: impl Into<String>,
        blob: Vec<u8>,
    ) -> FontId {
        let mut entry = FontEntry::new(family, blob);
        entry.system = true;
        self.insert_font_entry(entry)
    }

    /// Ensure every system font this build provides is registered and the
    /// preferred default is designated. Always registers the Inter fallback; on
    /// native it also registers (and defaults to) the embedded Noto Sans KR. On
    /// wasm the default (Noto) is registered later from a runtime-fetched blob
    /// via [`Self::register_system_font`]. Re-hydrates any stripped system
    /// blobs first. Returns the preferred default id. Idempotent.
    pub(crate) fn ensure_system_fonts(&mut self) -> FontId {
        self.rehydrate_system_fonts();
        self.ensure_fallback_font();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.register_system_font(
                text::DEFAULT_FONT_FAMILY,
                text::DEFAULT_FONT_BYTES.to_vec(),
            );
        }
        self.default_font_id()
    }

    /// The preferred default font id for new text: Noto when it has been
    /// registered, else the (re-registered) Inter fallback.
    pub(crate) fn default_font_id(&mut self) -> FontId {
        let default_id = font_id_for_family(text::DEFAULT_FONT_FAMILY);
        if self.fonts.contains_key(&default_id) {
            return default_id;
        }
        self.ensure_fallback_font()
    }

    /// Re-hydrate the bytes of any system font whose blob was stripped on save.
    /// A stripped entry keeps its `family`; we refill it from the matching
    /// embedded font or, failing that, from
    /// any already-registered font of the same family that still carries bytes
    /// (this is how the web build refills the runtime-fetched Noto after a
    /// document load). Stripped entries with no available source are left empty
    /// — the renderer skips them until the source arrives, then this runs again.
    pub(crate) fn rehydrate_system_fonts(&mut self) {
        if !self.fonts.values().any(|e| e.system && e.blob.is_empty()) {
            return;
        }
        let mut sources: HashMap<String, Arc<Vec<u8>>> = HashMap::new();
        for (family, bytes) in text::embedded_system_fonts() {
            sources
                .entry(family.to_string())
                .or_insert_with(|| Arc::new(bytes.to_vec()));
        }
        for entry in self.fonts.values() {
            if !entry.blob.is_empty() {
                sources
                    .entry(entry.family.clone())
                    .or_insert_with(|| entry.blob.clone());
            }
        }
        let mut changed = false;
        for entry in self.fonts.values_mut() {
            if entry.system && entry.blob.is_empty() {
                if let Some(bytes) = sources.get(&entry.family) {
                    entry.blob_hash = text::fnv1a_64(bytes);
                    entry.blob = bytes.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.generation += 1;
        }
    }

    /// Register a font blob, returning the deterministic [`FontId`] derived from
    /// its family/name. The UI derives uploaded families from filenames, so a
    /// re-upload of the same filename replaces/refills the same registry entry
    /// instead of depending on registration order.
    pub(crate) fn add_font(&mut self, family: impl Into<String>, blob: Vec<u8>) -> FontId {
        self.insert_font_entry(FontEntry::new(family, blob))
    }

    /// Insert externally-persisted fonts under their deterministic family/name
    /// ids and rewrite text references from any legacy sequential ids. System
    /// fonts arrive with their blobs stripped (see [`FontEntry`]); re-hydration
    /// refills them from embedded/registered sources so the restored references
    /// render without the document carrying the bytes.
    pub(crate) fn restore_fonts(
        &mut self,
        fonts: &std::collections::HashMap<FontId, FontEntry>,
    ) {
        let mut remap: HashMap<FontId, FontId> = HashMap::new();
        for (old_id, entry) in fonts {
            let new_id = self.insert_font_entry(entry.clone());
            if new_id != *old_id {
                remap.insert(*old_id, new_id);
            }
        }

        if !remap.is_empty() {
            for layer in self.layers.iter_mut() {
                if let Layer::Text { style, content, .. } = &mut layer.layer {
                    if let Some(&new_id) = remap.get(&style.font_id) {
                        style.font_id = new_id;
                    }
                    for span in content.spans.iter_mut() {
                        if let Some(of) = span.override_font {
                            if let Some(&new_id) = remap.get(&of) {
                                span.override_font = Some(new_id);
                            }
                        }
                    }
                }
            }
            self.generation += 1;
        }
        self.rehydrate_system_fonts();
    }

    fn insert_font_entry(&mut self, entry: FontEntry) -> FontId {
        let id = self.font_id_for_entry_family(&entry.family);
        let changed = match self.fonts.get(&id) {
            Some(existing)
                if normalized_font_id_name(&existing.family)
                    == normalized_font_id_name(&entry.family)
                    && entry.blob.is_empty()
                    && !existing.blob.is_empty() =>
            {
                false
            }
            Some(existing)
                if existing.family == entry.family
                    && existing.blob == entry.blob
                    && existing.blob_hash == entry.blob_hash
                    && existing.system == entry.system =>
            {
                false
            }
            _ => true,
        };
        if changed {
            self.fonts.insert(id, entry);
            self.generation += 1;
        }
        id
    }

    fn font_id_for_entry_family(&self, family: &str) -> FontId {
        let mut id = font_id_for_family(family);
        let target = normalized_font_id_name(family);
        while let Some(existing) = self.fonts.get(&id) {
            if normalized_font_id_name(&existing.family) == target {
                return id;
            }
            id += 1;
            if id >= JS_SAFE_INTEGER_LIMIT {
                id = MIN_DETERMINISTIC_FONT_ID;
            }
        }
        id
    }

    /// Rewrite any text reference whose [`FontId`] is not present in
    /// [`Self::fonts`] to the default/fallback font.
    ///
    /// System fonts are registered lazily (via [`Self::ensure_system_fonts`] /
    /// `list_fonts`), so a restored document or loaded snapshot can carry a text
    /// layer pointing at an id with no font behind it. The renderer skips such a
    /// layer entirely ("font_id N is not registered with the engine"). With
    /// deterministic ids there is no meaningful font to create at that arbitrary
    /// legacy id, so references are moved to a real default id instead.
    pub(crate) fn backfill_missing_text_fonts(&mut self) {
        let registered: std::collections::HashSet<FontId> =
            self.fonts.keys().copied().collect();
        let mut changed = false;
        for entry in &self.layers {
            if let Layer::Text { style, content, .. } = &entry.layer {
                if !registered.contains(&style.font_id) {
                    changed = true;
                }
                for span in &content.spans {
                    if let Some(id) = span.override_font {
                        if !registered.contains(&id) {
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            return;
        }
        let fallback_id = self.default_font_id();
        let registered: std::collections::HashSet<FontId> =
            self.fonts.keys().copied().collect();
        for entry in &mut self.layers {
            if let Layer::Text { style, content, .. } = &mut entry.layer {
                if !registered.contains(&style.font_id) {
                    style.font_id = fallback_id;
                }
                for span in &mut content.spans {
                    if let Some(id) = span.override_font {
                        if !registered.contains(&id) {
                            span.override_font = Some(fallback_id);
                        }
                    }
                }
            }
        }
        self.generation += 1;
    }

    /// Drop fonts not referenced by any [`Layer::Text`] entry. Returns the
    /// number of fonts evicted. Bundled system fonts (Inter + Noto) are never
    /// evicted — they must stay selectable, and on the web build the runtime-
    /// fetched default would not be re-registered until the next page load.
    pub(crate) fn remove_unused_fonts(&mut self) -> usize {
        let mut referenced: std::collections::HashSet<FontId> =
            std::collections::HashSet::new();
        for entry in &self.layers {
            if let Layer::Text { style, content, .. } = &entry.layer {
                referenced.insert(style.font_id);
                for span in &content.spans {
                    if let Some(id) = span.override_font {
                        referenced.insert(id);
                    }
                }
            }
        }
        let before = self.fonts.len();
        self.fonts
            .retain(|id, e| e.system || referenced.contains(id));
        let removed = before - self.fonts.len();
        if removed > 0 {
            self.generation += 1;
        }
        removed
    }

    /// Attach `mask` to layer `layer_idx`, replacing its mask reference.
    /// Returns the new mask id.
    pub(crate) fn set_mask(&mut self, layer_idx: usize, mask: MaskData) -> MaskId {
        let id = self.next_mask_id;
        self.next_mask_id += 1;
        self.masks.insert(id, mask);
        self.layers[layer_idx].mask = Some(id);
        self.generation += 1;
        id
    }

    /// Like [`Self::set_mask`], also storing how the mask was made, so it can
    /// be edited (gradient handles) and persisted.
    pub(crate) fn set_mask_with_params(
        &mut self,
        layer_idx: usize,
        mask: MaskData,
        params: MaskParams,
    ) -> MaskId {
        let id = self.set_mask(layer_idx, mask);
        self.mask_params.insert(id, params);
        id
    }

    /// How layer `layer_idx`'s mask was made, if it has one with params.
    pub fn get_mask_params(&self, layer_idx: usize) -> Option<&MaskParams> {
        let id = self.layers[layer_idx].mask?;
        self.mask_params.get(&id)
    }

    /// Remove layer `layer_idx`'s mask and its params, and reset its inversion.
    pub(crate) fn remove_mask(&mut self, layer_idx: usize) {
        if let Some(id) = self.layers[layer_idx].mask.take() {
            self.masks.remove(&id);
            self.mask_params.remove(&id);
        }
        self.layers[layer_idx].mask_inverted = false;
        self.generation += 1;
    }
}

fn clamp_finite_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Known colour spaces with their chromaticities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorSpace {
    /// Standard sRGB (IEC 61966-2-1). Gamma ≈ 2.2 (piecewise).
    Srgb,
    /// Linear sRGB — same primaries as sRGB but no gamma.
    LinearSrgb,
    /// ACEScct — ACES AP1 primaries with the log-with-toe transfer function.
    /// Scene-referred, wide-gamut, log-encoded. Default internal working space.
    AcesCct,
    /// Adobe RGB (1998). Wider gamut, gamma 2.2.
    AdobeRgb,
    /// Display P3 (DCI-P3 with D65 white point). Used in Apple displays.
    DisplayP3,
    /// ProPhoto RGB. Very wide gamut, gamma 1.8.
    ProPhotoRgb,
    /// Untagged or an unrecognised profile — treated as sRGB.
    Unknown,
}

impl Default for ColorSpace {
    fn default() -> Self {
        ColorSpace::Srgb
    }
}

impl ColorSpace {
    /// Human-readable name.
    pub fn name(&self) -> &str {
        match self {
            ColorSpace::Srgb => "sRGB",
            ColorSpace::LinearSrgb => "Linear sRGB",
            ColorSpace::AcesCct => "ACEScct (ACES AP1 log)",
            ColorSpace::AdobeRgb => "Adobe RGB (1998)",
            ColorSpace::DisplayP3 => "Display P3",
            ColorSpace::ProPhotoRgb => "ProPhoto RGB",
            ColorSpace::Unknown => "Unknown (sRGB)",
        }
    }

    /// Whether this space uses a non-linear transfer function (gamma or log).
    pub fn is_gamma_encoded(&self) -> bool {
        !matches!(self, ColorSpace::LinearSrgb | ColorSpace::AcesCct)
    }
}

/// A 3×3 colour transform matrix (row-major, applied as: out = M * in).
/// Transforms linear RGB values between colour spaces.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorMatrix3x3 {
    pub m: [[f32; 3]; 3],
}

impl ColorMatrix3x3 {
    /// The matrix that leaves colours unchanged.
    pub const IDENTITY: Self = Self {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    /// Apply matrix to an RGB triple.
    pub fn apply(&self, r: f32, g: f32, b: f32) -> (f32, f32, f32) {
        let out_r = self.m[0][0] * r + self.m[0][1] * g + self.m[0][2] * b;
        let out_g = self.m[1][0] * r + self.m[1][1] * g + self.m[1][2] * b;
        let out_b = self.m[2][0] * r + self.m[2][1] * g + self.m[2][2] * b;
        (out_r, out_g, out_b)
    }

    /// Adobe RGB (1998) → linear sRGB matrix.
    /// Derived from Bradford-adapted primaries.
    pub const ADOBE_RGB_TO_LINEAR_SRGB: Self = Self {
        m: [
            [1.3985, -0.3086, -0.0908], // R row
            [-0.0827, 1.1316, -0.0489], // G row
            [0.0172, -0.0603, 1.0431],  // B row
        ],
    };

    /// Display P3 → linear sRGB matrix.
    pub const DISPLAY_P3_TO_LINEAR_SRGB: Self = Self {
        m: [
            [1.2249, -0.2247, 0.0000],
            [-0.0420, 1.0419, 0.0000],
            [-0.0197, -0.0786, 1.0983],
        ],
    };

    /// ProPhoto RGB → linear sRGB matrix.
    pub const PROPHOTO_TO_LINEAR_SRGB: Self = Self {
        m: [
            [1.3460, -0.2556, -0.0511],
            [-0.5446, 1.5082, 0.0205],
            [0.0000, 0.0000, 1.2152],
        ],
    };

    /// linear sRGB → Display P3 matrix (inverse of DISPLAY_P3_TO_LINEAR_SRGB).
    pub const LINEAR_SRGB_TO_DISPLAY_P3: Self = Self {
        m: [
            [0.8225, 0.1774, 0.0000],
            [0.0332, 0.9669, 0.0000],
            [0.0171, 0.0724, 0.9105],
        ],
    };

    /// Linear sRGB → ACES AP1 (gamut matrix; apply ACEScct OETF afterwards for ACEScct).
    /// Source: ACES S-2014-004 reference matrices.
    pub const LINEAR_SRGB_TO_AP1: Self = Self {
        m: [
            [0.6130974, 0.3395229, 0.0473796],
            [0.0701442, 0.9163569, 0.0134989],
            [0.0205687, 0.1095698, 0.8698615],
        ],
    };

    /// ACES AP1 → linear sRGB (inverse of LINEAR_SRGB_TO_AP1).
    pub const AP1_TO_LINEAR_SRGB: Self = Self {
        m: [
            [1.7049908, -0.6217721, -0.0832185],
            [-0.1301592, 1.1407727, -0.0106135],
            [-0.0239210, -0.1289920, 1.1529130],
        ],
    };

    /// Adobe RGB → AP1 directly (= LINEAR_SRGB_TO_AP1 × ADOBE_RGB_TO_LINEAR_SRGB).
    pub const ADOBE_RGB_TO_AP1: Self =
        Self::LINEAR_SRGB_TO_AP1.const_mul(&Self::ADOBE_RGB_TO_LINEAR_SRGB);

    /// Display P3 → AP1 directly (= LINEAR_SRGB_TO_AP1 × DISPLAY_P3_TO_LINEAR_SRGB).
    pub const DISPLAY_P3_TO_AP1: Self =
        Self::LINEAR_SRGB_TO_AP1.const_mul(&Self::DISPLAY_P3_TO_LINEAR_SRGB);

    /// ProPhoto RGB → AP1 directly (= LINEAR_SRGB_TO_AP1 × PROPHOTO_TO_LINEAR_SRGB).
    pub const PROPHOTO_TO_AP1: Self =
        Self::LINEAR_SRGB_TO_AP1.const_mul(&Self::PROPHOTO_TO_LINEAR_SRGB);

    /// AP1 → Display P3 directly (= LINEAR_SRGB_TO_DISPLAY_P3 × AP1_TO_LINEAR_SRGB).
    pub const AP1_TO_DISPLAY_P3: Self =
        Self::LINEAR_SRGB_TO_DISPLAY_P3.const_mul(&Self::AP1_TO_LINEAR_SRGB);

    /// Multiply two matrices at compile time: self × rhs (apply rhs first, then self).
    pub const fn const_mul(&self, rhs: &Self) -> Self {
        let a = &self.m;
        let b = &rhs.m;
        Self {
            m: [
                [
                    a[0][0] * b[0][0] + a[0][1] * b[1][0] + a[0][2] * b[2][0],
                    a[0][0] * b[0][1] + a[0][1] * b[1][1] + a[0][2] * b[2][1],
                    a[0][0] * b[0][2] + a[0][1] * b[1][2] + a[0][2] * b[2][2],
                ],
                [
                    a[1][0] * b[0][0] + a[1][1] * b[1][0] + a[1][2] * b[2][0],
                    a[1][0] * b[0][1] + a[1][1] * b[1][1] + a[1][2] * b[2][1],
                    a[1][0] * b[0][2] + a[1][1] * b[1][2] + a[1][2] * b[2][2],
                ],
                [
                    a[2][0] * b[0][0] + a[2][1] * b[1][0] + a[2][2] * b[2][0],
                    a[2][0] * b[0][1] + a[2][1] * b[1][1] + a[2][2] * b[2][1],
                    a[2][0] * b[0][2] + a[2][1] * b[1][2] + a[2][2] * b[2][2],
                ],
            ],
        }
    }

    /// Multiply two matrices at runtime: self × rhs (apply rhs first, then self).
    pub fn mul(&self, rhs: &Self) -> Self {
        self.const_mul(rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_new_full_is_all_opaque() {
        let m = MaskData::new_full(4, 4);
        assert!(m.pixels.iter().all(|&p| p == 255));
    }

    #[test]
    fn add_font_uses_deterministic_name_ids() {
        let restored = FontEntry::new("Restored", b"restored-font-bytes".to_vec());
        let mut persisted = std::collections::HashMap::new();
        persisted.insert(0u64, restored.clone());

        let mut stack = LayerStack::new();
        stack.restore_fonts(&persisted);
        let restored_id = font_id_for_family("Restored");
        assert!(restored_id >= MIN_DETERMINISTIC_FONT_ID);
        assert!(stack.fonts.contains_key(&restored_id));
        assert!(!stack.fonts.contains_key(&0));

        // Registering a different font must not overwrite the restored font's
        // deterministic id.
        let new_id = stack.add_font("New", b"different-font-bytes".to_vec());
        assert_ne!(new_id, restored_id);
        assert_eq!(
            stack.fonts.get(&restored_id).map(|e| e.blob_hash),
            Some(restored.blob_hash),
            "restored font was clobbered",
        );
    }

    #[test]
    fn mask_new_empty_is_all_transparent() {
        let m = MaskData::new_empty(4, 4);
        assert!(m.pixels.iter().all(|&p| p == 0));
    }

    // ── Linear gradient ──────────────────────────────────────────────────────

    #[test]
    fn linear_gradient_top_to_bottom() {
        let mut m = MaskData::new_empty(1, 256);
        m.fill_linear_gradient(0.0, 0.0, 0.0, 256.0);
        // First pixel near 0, last pixel near 255
        assert!(m.pixels[0] < 2, "top should be ~0, got {}", m.pixels[0]);
        assert!(
            m.pixels[255] > 253,
            "bottom should be ~255, got {}",
            m.pixels[255]
        );
        // Monotonically non-decreasing
        for i in 1..256 {
            assert!(m.pixels[i] >= m.pixels[i - 1]);
        }
    }

    #[test]
    fn linear_gradient_left_to_right() {
        let mut m = MaskData::new_empty(256, 1);
        m.fill_linear_gradient(0.0, 0.0, 256.0, 0.0);
        assert!(m.pixels[0] < 2);
        assert!(m.pixels[255] > 253);
        for i in 1..256 {
            assert!(m.pixels[i] >= m.pixels[i - 1]);
        }
    }

    #[test]
    fn linear_gradient_clamps_outside_range() {
        let mut m = MaskData::new_empty(100, 1);
        // Gradient from x=25 to x=75 — pixels before 25 should be 0, after 75 should be 255
        m.fill_linear_gradient(25.0, 0.0, 75.0, 0.0);
        assert_eq!(m.pixels[0], 0, "before gradient start should be 0");
        assert_eq!(m.pixels[99], 255, "after gradient end should be 255");
    }

    #[test]
    fn linear_gradient_reversed_direction() {
        let mut m = MaskData::new_empty(1, 100);
        // Bottom to top: y2 < y1
        m.fill_linear_gradient(0.0, 100.0, 0.0, 0.0);
        // First row (y=0) is the "end" → near 255, last row (y=99) is the "start" → near 0
        assert!(
            m.pixels[0] > 250,
            "top should be bright, got {}",
            m.pixels[0]
        );
        assert!(
            m.pixels[99] < 5,
            "bottom should be dark, got {}",
            m.pixels[99]
        );
    }

    // ── Radial gradient ──────────────────────────────────────────────────────

    #[test]
    fn radial_gradient_center_is_bright_edge_is_dark() {
        let mut m = MaskData::new_empty(101, 101);
        m.fill_radial_gradient(50.5, 50.5, 50.0);
        let center = m.pixels[50 * 101 + 50];
        let corner = m.pixels[0]; // (0,0)
        assert!(center > 250, "center should be ~255, got {center}");
        assert!(corner < 5, "corner should be ~0, got {corner}");
    }

    #[test]
    fn radial_gradient_symmetry() {
        let mut m = MaskData::new_empty(100, 100);
        m.fill_radial_gradient(50.0, 50.0, 40.0);
        // Check horizontal symmetry around center
        for y in 0..100 {
            let left = m.pixels[y * 100 + 10];
            let right = m.pixels[y * 100 + 89];
            assert!(
                (left as i16 - right as i16).unsigned_abs() <= 1,
                "row {y}: left={left}, right={right} should be symmetric"
            );
        }
    }

    #[test]
    fn radial_gradient_outside_radius_is_zero() {
        let mut m = MaskData::new_empty(200, 200);
        m.fill_radial_gradient(100.0, 100.0, 30.0);
        // Pixel at (0, 0) is well outside radius=30 from center=(100,100)
        assert_eq!(m.pixels[0], 0);
        // Pixel at (199, 199) also outside
        assert_eq!(m.pixels[199 * 200 + 199], 0);
    }

    // ── LayerStack mask management ───────────────────────────────────────────

    #[test]
    fn set_mask_attaches_to_layer() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        let mask = MaskData::new_full(10, 10);
        let id = stack.set_mask(0, mask);
        assert_eq!(stack.layers[0].mask, Some(id));
        assert!(stack.masks.contains_key(&id));
    }

    #[test]
    fn remove_mask_detaches_from_layer() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        let mask = MaskData::new_full(10, 10);
        let id = stack.set_mask(0, mask);
        stack.remove_mask(0);
        assert_eq!(stack.layers[0].mask, None);
        assert!(!stack.masks.contains_key(&id));
    }

    #[test]
    fn set_mask_bumps_generation() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        let gen_before = stack.generation;
        stack.set_mask(0, MaskData::new_empty(1, 1));
        assert!(stack.generation > gen_before);
    }

    #[test]
    fn multiple_masks_get_unique_ids() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        stack.add_adjustment_layer(vec![]);
        let id1 = stack.set_mask(0, MaskData::new_full(1, 1));
        let id2 = stack.set_mask(1, MaskData::new_empty(1, 1));
        assert_ne!(id1, id2);
    }

    // ── MaskParams storage ───────────────────────────────────────────────

    #[test]
    fn set_mask_with_params_stores_params() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        let mask = MaskData::new_empty(100, 100);
        let params = MaskParams::Linear {
            x1: 0.0,
            y1: 0.0,
            x2: 0.0,
            y2: 100.0,
        };
        let id = stack.set_mask_with_params(0, mask, params);
        assert!(stack.mask_params.contains_key(&id));
        match stack.get_mask_params(0) {
            Some(MaskParams::Linear { y2, .. }) => assert_eq!(*y2, 100.0),
            other => panic!("expected Linear params, got {:?}", other),
        }
    }

    #[test]
    fn set_mask_with_params_radial() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        let mask = MaskData::new_empty(100, 100);
        let params = MaskParams::Radial {
            cx: 50.0,
            cy: 50.0,
            radius: 40.0,
        };
        stack.set_mask_with_params(0, mask, params);
        match stack.get_mask_params(0) {
            Some(MaskParams::Radial { cx, cy, radius }) => {
                assert_eq!(*cx, 50.0);
                assert_eq!(*cy, 50.0);
                assert_eq!(*radius, 40.0);
            }
            other => panic!("expected Radial params, got {:?}", other),
        }
    }

    #[test]
    fn remove_mask_clears_params() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        let mask = MaskData::new_empty(10, 10);
        let params = MaskParams::Linear {
            x1: 0.0,
            y1: 0.0,
            x2: 10.0,
            y2: 0.0,
        };
        let id = stack.set_mask_with_params(0, mask, params);
        stack.remove_mask(0);
        assert!(!stack.mask_params.contains_key(&id));
        assert!(stack.get_mask_params(0).is_none());
    }

    #[test]
    fn get_mask_params_returns_none_without_mask() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        assert!(stack.get_mask_params(0).is_none());
    }

    #[test]
    fn set_mask_without_params_has_no_params() {
        let mut stack = LayerStack::new();
        stack.add_adjustment_layer(vec![]);
        stack.set_mask(0, MaskData::new_full(10, 10));
        // set_mask (not set_mask_with_params) should not store params
        assert!(stack.get_mask_params(0).is_none());
    }

    // ── Text layers & font cache ─────────────────────────────────────────

    #[test]
    fn add_font_returns_distinct_ids_for_different_blobs() {
        let mut stack = LayerStack::new();
        let a = stack.add_font("A", b"alpha".to_vec());
        let b = stack.add_font("B", b"beta".to_vec());
        assert_ne!(a, b);
        assert_eq!(stack.fonts.len(), 2);
        assert!(a >= MIN_DETERMINISTIC_FONT_ID && b >= MIN_DETERMINISTIC_FONT_ID);
    }

    #[test]
    fn add_font_ids_are_name_based_not_content_based() {
        let mut stack = LayerStack::new();
        let a = stack.add_font("First", b"same".to_vec());
        let b = stack.add_font("Second-call-different-label", b"same".to_vec());
        assert_ne!(a, b);
        assert_eq!(stack.fonts.len(), 2);
    }

    #[test]
    fn add_font_bumps_generation_only_when_entry_changes() {
        let mut stack = LayerStack::new();
        let g0 = stack.generation;
        stack.add_font("A", b"x".to_vec());
        let g1 = stack.generation;
        assert!(g1 > g0);
        stack.add_font("A", b"x".to_vec());
        assert_eq!(
            stack.generation, g1,
            "unchanged same-name font should not bump generation"
        );
        stack.add_font("A", b"y".to_vec());
        assert!(
            stack.generation > g1,
            "same-name replacement should bump generation"
        );
    }

    #[test]
    fn system_font_blob_is_stripped_on_save_and_rehydrated_on_load() {
        use base64::Engine as _;
        let mut stack = LayerStack::new();
        let bytes = b"PRETEND-SYSTEM-FONT-BYTES".to_vec();
        let id = stack.register_system_font("TestSystem", bytes.clone());
        // A text layer references it so it is meaningful and survives pruning.
        stack.add_text_layer(TextContent::new("hi"), TextStyle::new(id, 32.0));

        let json = serde_json::to_string(&stack).expect("serialize");
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        assert!(
            !json.contains(&b64),
            "system font bytes must not be persisted into the document"
        );

        // A fresh deserialize arrives with the system blob stripped.
        let mut loaded: LayerStack = serde_json::from_str(&json).expect("deserialize");
        let entry = loaded.fonts.get(&id).expect("font entry survives load");
        assert!(entry.system, "system flag must round-trip");
        assert!(
            entry.blob.is_empty(),
            "blob must be empty before re-hydration"
        );

        // A same-family source (mirroring the web's runtime-fetched Noto) lets
        // re-hydration refill the stripped bytes without a document carrying them.
        loaded.register_system_font("TestSystem", bytes.clone());
        loaded.rehydrate_system_fonts();
        let entry = loaded.fonts.get(&id).expect("font entry");
        assert_eq!(
            *entry.blob, bytes,
            "system font re-hydrated from same-family source"
        );
    }

    #[test]
    fn restore_fonts_migrates_legacy_ids_to_deterministic_ids() {
        // Reproduces the web corruption from order-dependent ids: a snapshot
        // saved when Noto was id 0 is restored into a session where bundled
        // fonts now use deterministic name ids. The old text reference must be
        // rewritten to Noto's deterministic id without dropping live bytes.
        let mut stack = LayerStack::new();
        let inter = stack.register_system_font("Inter", b"inter-bytes".to_vec());
        let noto =
            stack.register_system_font("Noto Sans KR", b"noto-bytes".to_vec());
        assert!(inter >= MIN_DETERMINISTIC_FONT_ID);
        assert!(noto >= MIN_DETERMINISTIC_FONT_ID);
        assert_ne!(inter, noto);

        // A restored text layer references legacy font id 0, which was Noto in
        // the saved document.
        stack.add_text_layer(TextContent::new("안녕"), TextStyle::new(0, 32.0));

        // The snapshot's stripped font map: legacy id 0 = Noto, legacy id 1 = Inter.
        let mut snap: HashMap<FontId, FontEntry> = HashMap::new();
        let mut noto_stripped = FontEntry::new("Noto Sans KR", Vec::new());
        noto_stripped.system = true;
        let mut inter_stripped = FontEntry::new("Inter", Vec::new());
        inter_stripped.system = true;
        snap.insert(0, noto_stripped);
        snap.insert(1, inter_stripped);

        stack.restore_fonts(&snap);

        assert_eq!(stack.fonts[&inter].family, "Inter");
        assert_eq!(stack.fonts[&noto].family, "Noto Sans KR");
        assert!(
            !stack.fonts[&inter].blob.is_empty() && !stack.fonts[&noto].blob.is_empty()
        );
        assert!(!stack.fonts.contains_key(&0));
        assert!(!stack.fonts.contains_key(&1));
        let Layer::Text { style, .. } = &stack.layers[0].layer else {
            panic!("expected a text layer");
        };
        assert_eq!(
            style.font_id, noto,
            "legacy system-font ref was not migrated to deterministic Noto id"
        );
    }

    #[test]
    fn add_text_layer_appends_with_defaults() {
        let mut stack = LayerStack::new();
        let font_id = stack.add_font("Sans", b"font-bytes".to_vec());
        let idx = stack
            .add_text_layer(TextContent::new("Hello"), TextStyle::new(font_id, 32.0));
        assert_eq!(idx, 0);
        let entry = &stack.layers[0];
        assert!(entry.visible);
        assert_eq!(entry.opacity, 1.0);
        assert_eq!(entry.blend_mode, BlendMode::Normal);
        match &entry.layer {
            Layer::Text { content, style, .. } => {
                assert_eq!(content.text, "Hello");
                assert_eq!(style.font_id, font_id);
                assert_eq!(style.size_px, 32.0);
            }
            other => panic!("expected text layer, got {other:?}"),
        }
    }

    #[test]
    fn backfill_missing_text_fonts_rewrites_dangling_reference_to_default() {
        let mut stack = LayerStack::new();
        // Text layer references font id 7, which no font backs (mimics a
        // restored doc/snapshot whose default font wasn't serialized).
        stack.add_text_layer(TextContent::new("Hi"), TextStyle::new(7, 24.0));
        assert!(!stack.fonts.contains_key(&7));

        stack.backfill_missing_text_fonts();

        let fallback_id = font_id_for_family(text::FALLBACK_FONT_FAMILY);
        assert!(!stack.fonts.contains_key(&7));
        assert!(stack.fonts.contains_key(&fallback_id));
        let Layer::Text { style, .. } = &stack.layers[0].layer else {
            panic!("expected a text layer");
        };
        assert_eq!(style.font_id, fallback_id);
    }

    #[test]
    fn backfill_missing_text_fonts_leaves_registered_references_untouched() {
        let mut stack = LayerStack::new();
        let font_id = stack.add_font("Sans", b"font-bytes".to_vec());
        stack.add_text_layer(TextContent::new("Hi"), TextStyle::new(font_id, 24.0));
        let before = stack.fonts.get(&font_id).map(|e| e.blob_hash);

        stack.backfill_missing_text_fonts();

        assert_eq!(
            stack.fonts.len(),
            1,
            "should not add a font when all refs resolve"
        );
        assert_eq!(stack.fonts.get(&font_id).map(|e| e.blob_hash), before);
    }

    #[test]
    fn remove_unused_fonts_keeps_system_fonts_even_when_unreferenced() {
        let mut stack = LayerStack::new();
        let sys = stack.register_system_font("TestSystem", b"sys-bytes".to_vec());
        let uploaded = stack.add_font("Upload", b"upload-bytes".to_vec());
        // Neither is referenced by a text layer.
        let removed = stack.remove_unused_fonts();
        assert_eq!(
            removed, 1,
            "only the uploaded, unreferenced font is dropped"
        );
        assert!(
            stack.fonts.contains_key(&sys),
            "system font must survive pruning"
        );
        assert!(!stack.fonts.contains_key(&uploaded));
    }

    #[test]
    fn remove_unused_fonts_keeps_referenced_and_drops_others() {
        let mut stack = LayerStack::new();
        let used = stack.add_font("Used", b"u".to_vec());
        let _orphan = stack.add_font("Orphan", b"o".to_vec());
        stack.add_text_layer(TextContent::new("hi"), TextStyle::new(used, 16.0));
        let removed = stack.remove_unused_fonts();
        assert_eq!(removed, 1);
        assert!(stack.fonts.contains_key(&used));
        assert_eq!(stack.fonts.len(), 1);
    }

    #[test]
    fn remove_unused_fonts_keeps_span_referenced_fonts() {
        let mut stack = LayerStack::new();
        let primary = stack.add_font("Primary", b"p".to_vec());
        let secondary = stack.add_font("Secondary", b"s".to_vec());
        let mut content = TextContent::new("ab");
        content.spans.push(TextSpan {
            range: 1..2,
            override_font: Some(secondary),
            override_color: None,
            override_size_px: None,
            override_weight: None,
            override_italic: None,
        });
        stack.add_text_layer(content, TextStyle::new(primary, 16.0));
        assert_eq!(stack.remove_unused_fonts(), 0);
        assert_eq!(stack.fonts.len(), 2);
    }

    #[test]
    fn layer_stack_serde_round_trip_with_text_layer() {
        let mut stack = LayerStack::new();
        let font_id = stack.add_font("Sans", b"abc".to_vec());
        stack.add_text_layer(TextContent::new("Hi"), TextStyle::new(font_id, 24.0));

        let json = serde_json::to_string(&stack).unwrap();
        let back: LayerStack = serde_json::from_str(&json).unwrap();
        assert_eq!(back.layers.len(), 1);
        assert_eq!(back.fonts.len(), 1);
        match &back.layers[0].layer {
            Layer::Text { content, style, .. } => {
                assert_eq!(content.text, "Hi");
                assert_eq!(style.font_id, font_id);
            }
            other => panic!("expected text layer, got {other:?}"),
        }
        assert_eq!(back.fonts[&font_id].blob.as_slice(), b"abc");
    }

    #[test]
    fn curve_lut_respects_endpoint_clamps() {
        let lut = build_curve_lut_from_points(
            &[
                CurveControlPoint { x: 0.0, y: 0.2 },
                CurveControlPoint { x: 64.0, y: 0.25 },
                CurveControlPoint { x: 128.0, y: 0.5 },
                CurveControlPoint { x: 192.0, y: 0.75 },
                CurveControlPoint { x: 255.0, y: 0.8 },
            ],
            CurveRange::Tone,
        );
        assert!(
            (lut[0] - 0.2).abs() < 0.0001,
            "left clamp should drive lut[0]"
        );
        assert!(
            (lut[255] - 0.8).abs() < 0.0001,
            "right clamp should drive lut[255]"
        );
    }

    // ── Colour-space conversion tests ────────────────────────────────────────

    const EPSILON: f32 = 1e-4;

    fn assert_approx_eq(a: f32, b: f32, label: &str) {
        assert!(
            (a - b).abs() < EPSILON,
            "{label}: expected {b:.6}, got {a:.6} (diff {:.2e})",
            (a - b).abs()
        );
    }

    fn assert_triple_approx_eq(got: (f32, f32, f32), want: (f32, f32, f32), label: &str) {
        assert_approx_eq(got.0, want.0, &format!("{label} R"));
        assert_approx_eq(got.1, want.1, &format!("{label} G"));
        assert_approx_eq(got.2, want.2, &format!("{label} B"));
    }

    // Matrix × its inverse should equal identity.
    fn assert_matrix_inverse(m: &ColorMatrix3x3, inv: &ColorMatrix3x3, label: &str) {
        let product = m.const_mul(inv);
        let id = ColorMatrix3x3::IDENTITY;
        for i in 0..3 {
            for j in 0..3 {
                assert_approx_eq(
                    product.m[i][j],
                    id.m[i][j],
                    &format!("{label} [{i}][{j}]"),
                );
            }
        }
    }

    #[test]
    fn neutral_colour_params_are_a_multiplier_of_one() {
        // The no-op gate used to compare saturation against 0.0, so asking for
        // monochrome was thrown away and asking for the identity ran a pass.
        assert_eq!(ColorParams::default(), ColorParams::NEUTRAL);
        assert!(ColorParams::NEUTRAL.is_neutral());
        assert!(!ColorParams {
            saturation: 0.0,
            ..ColorParams::NEUTRAL
        }
        .is_neutral());
    }

    #[test]
    fn linear_srgb_to_ap1_inverse_is_identity() {
        assert_matrix_inverse(
            &ColorMatrix3x3::LINEAR_SRGB_TO_AP1,
            &ColorMatrix3x3::AP1_TO_LINEAR_SRGB,
            "LINEAR_SRGB_TO_AP1 × AP1_TO_LINEAR_SRGB",
        );
    }

    #[test]
    fn ap1_to_linear_srgb_inverse_is_identity() {
        assert_matrix_inverse(
            &ColorMatrix3x3::AP1_TO_LINEAR_SRGB,
            &ColorMatrix3x3::LINEAR_SRGB_TO_AP1,
            "AP1_TO_LINEAR_SRGB × LINEAR_SRGB_TO_AP1",
        );
    }

    #[test]
    fn display_p3_to_linear_srgb_inverse_is_identity() {
        assert_matrix_inverse(
            &ColorMatrix3x3::DISPLAY_P3_TO_LINEAR_SRGB,
            &ColorMatrix3x3::LINEAR_SRGB_TO_DISPLAY_P3,
            "DISPLAY_P3_TO_LINEAR_SRGB × LINEAR_SRGB_TO_DISPLAY_P3",
        );
    }

    // ACEScct transfer function round-trips.

    fn acescct_to_linear(v: f32) -> f32 {
        if v < 0.155_251_141_6 {
            (v - 0.072_905_534_2) / 10.540_237_74
        } else {
            f32::powf(2.0, v * 17.52 - 9.72)
        }
    }

    fn linear_to_acescct(v: f32) -> f32 {
        if v <= 0.007_812_5 {
            10.540_237_74 * v + 0.072_905_534_2
        } else {
            (v.max(f32::MIN_POSITIVE).log2() + 9.72) / 17.52
        }
    }

    #[test]
    fn acescct_transfer_function_round_trips() {
        for &lin in &[
            0.0, 0.001, 0.007, 0.0078125, 0.01, 0.18, 0.5, 1.0, 2.0, 10.0,
        ] {
            let encoded = linear_to_acescct(lin);
            let decoded = acescct_to_linear(encoded);
            assert_approx_eq(decoded, lin, &format!("ACEScct round-trip @ {lin}"));
        }
    }

    #[test]
    fn acescct_midgrey_encodes_near_0_413() {
        // 18% grey (0.18 linear) should encode to ~0.4135884 in ACEScct.
        let encoded = linear_to_acescct(0.18);
        assert!(
            (encoded - 0.4135884).abs() < 1e-4,
            "18% grey ACEScct encoding: expected ~0.4135884, got {encoded:.7}"
        );
    }

    // sRGB → AP1 → sRGB round-trip via combined matrix.
    #[test]
    fn srgb_to_ap1_to_srgb_round_trips() {
        let test_colors: &[(f32, f32, f32)] = &[
            (0.0, 0.0, 0.0),
            (1.0, 1.0, 1.0),
            (0.18, 0.18, 0.18), // mid-grey
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, 0.0, 1.0),
            (0.5, 0.25, 0.75),
        ];
        for &(r, g, b) in test_colors {
            let ap1 = ColorMatrix3x3::LINEAR_SRGB_TO_AP1.apply(r, g, b);
            let back = ColorMatrix3x3::AP1_TO_LINEAR_SRGB.apply(ap1.0, ap1.1, ap1.2);
            assert_triple_approx_eq(
                back,
                (r, g, b),
                &format!("sRGB→AP1→sRGB ({r},{g},{b})"),
            );
        }
    }

    // Combined matrices must equal their two-step equivalents.
    #[test]
    fn adobe_rgb_to_ap1_equals_chained() {
        let chained = ColorMatrix3x3::LINEAR_SRGB_TO_AP1
            .const_mul(&ColorMatrix3x3::ADOBE_RGB_TO_LINEAR_SRGB);
        let combined = ColorMatrix3x3::ADOBE_RGB_TO_AP1;
        for i in 0..3 {
            for j in 0..3 {
                assert_approx_eq(
                    combined.m[i][j],
                    chained.m[i][j],
                    &format!("ADOBE_RGB_TO_AP1 [{i}][{j}]"),
                );
            }
        }
    }

    #[test]
    fn display_p3_to_ap1_equals_chained() {
        let chained = ColorMatrix3x3::LINEAR_SRGB_TO_AP1
            .const_mul(&ColorMatrix3x3::DISPLAY_P3_TO_LINEAR_SRGB);
        let combined = ColorMatrix3x3::DISPLAY_P3_TO_AP1;
        for i in 0..3 {
            for j in 0..3 {
                assert_approx_eq(
                    combined.m[i][j],
                    chained.m[i][j],
                    &format!("DISPLAY_P3_TO_AP1 [{i}][{j}]"),
                );
            }
        }
    }

    #[test]
    fn prophoto_to_ap1_equals_chained() {
        let chained = ColorMatrix3x3::LINEAR_SRGB_TO_AP1
            .const_mul(&ColorMatrix3x3::PROPHOTO_TO_LINEAR_SRGB);
        let combined = ColorMatrix3x3::PROPHOTO_TO_AP1;
        for i in 0..3 {
            for j in 0..3 {
                assert_approx_eq(
                    combined.m[i][j],
                    chained.m[i][j],
                    &format!("PROPHOTO_TO_AP1 [{i}][{j}]"),
                );
            }
        }
    }

    #[test]
    fn ap1_to_display_p3_equals_chained() {
        let chained = ColorMatrix3x3::LINEAR_SRGB_TO_DISPLAY_P3
            .const_mul(&ColorMatrix3x3::AP1_TO_LINEAR_SRGB);
        let combined = ColorMatrix3x3::AP1_TO_DISPLAY_P3;
        for i in 0..3 {
            for j in 0..3 {
                assert_approx_eq(
                    combined.m[i][j],
                    chained.m[i][j],
                    &format!("AP1_TO_DISPLAY_P3 [{i}][{j}]"),
                );
            }
        }
    }

    // Full sRGB → ACEScct → sRGB round-trip (encode, apply matrices, decode).
    #[test]
    fn srgb_to_acescct_to_srgb_round_trips() {
        let test_colors: &[(f32, f32, f32)] = &[
            (0.0, 0.0, 0.0),
            (1.0, 1.0, 1.0),
            (0.18, 0.18, 0.18),
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, 0.0, 1.0),
            (0.5, 0.3, 0.8),
        ];
        for &(r, g, b) in test_colors {
            // Forward: linear sRGB → AP1 → ACEScct
            let (ar, ag, ab) = ColorMatrix3x3::LINEAR_SRGB_TO_AP1.apply(r, g, b);
            let enc = (
                linear_to_acescct(ar),
                linear_to_acescct(ag),
                linear_to_acescct(ab),
            );

            // Reverse: ACEScct → AP1 → linear sRGB
            let dec = (
                acescct_to_linear(enc.0),
                acescct_to_linear(enc.1),
                acescct_to_linear(enc.2),
            );
            let back = ColorMatrix3x3::AP1_TO_LINEAR_SRGB.apply(dec.0, dec.1, dec.2);

            assert_triple_approx_eq(
                back,
                (r, g, b),
                &format!("sRGB→ACEScct→sRGB ({r},{g},{b})"),
            );
        }
    }
}
