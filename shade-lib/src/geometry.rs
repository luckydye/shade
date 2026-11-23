//! Pure 2D geometry shared by the image core and the canvas UI.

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

/// The document output frame in source-image pixels. Axis-aligned; may extend
/// beyond the source image.
pub type FrameRect = Rect;
