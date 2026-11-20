use serde::{Deserialize, Serialize};

/// Straight (non-premultiplied) RGBA in 0..1.
pub type Color = [f32; 4];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The rect used to compute the fit scale (what "zoom = 1" means).
pub type FitReference = Rect;

/// The document output frame in source-image pixels. Axis-aligned; may extend
/// beyond the source image.
pub type FrameRect = Rect;

/// World area every artboard is shown at, so images of different sizes read
/// the same on the canvas (`width * height * world_scale²`).
pub const ARTBOARD_AREA: f64 = 1600.0 * 1000.0;

/// A canvas positioned in world space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artboard {
    pub world_x: f64,
    pub world_y: f64,
    /// Image width of the artboard-local space.
    pub width: f64,
    pub height: f64,
}

impl Artboard {
    /// World units per artboard-local (image) unit: the media size scaled to
    /// [`ARTBOARD_AREA`], so every artboard reads the same size on the canvas.
    pub fn world_scale(&self) -> f64 {
        if !(self.width > 0.0 && self.height > 0.0) {
            return 1.0;
        }
        (ARTBOARD_AREA / (self.width * self.height)).sqrt()
    }

    pub fn world_width(&self) -> f64 {
        self.width * self.world_scale()
    }

    pub fn world_height(&self) -> f64 {
        self.height * self.world_scale()
    }
}

/// A rect placed on an artboard with an optional affine matrix `[a, b, c, d, e, f]`
/// (CSS matrix notation), applied in artboard-local space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlacedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub matrix: Option<[f64; 6]>,
}

/// World-space point shown at the screen center plus a zoom multiplier
/// (1.0 = fit reference fills the screen).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCamera {
    pub center_x: f64,
    pub center_y: f64,
    pub zoom: f64,
}

/// Clip rect in artboard-local coordinates; rotation in radians.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArtboardClip {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
}

/// World -> screen affine: `screen = world * scale + (dx, dy)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorldTransform {
    pub scale: f64,
    pub dx: f64,
    pub dy: f64,
}
