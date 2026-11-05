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

/// A canvas positioned in world space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artboard {
    pub world_x: f64,
    pub world_y: f64,
    pub width: f64,
    pub height: f64,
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
