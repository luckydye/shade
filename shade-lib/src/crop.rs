//! Crop / output-frame geometry from `crop-aspect.ts` and the frame helpers in
//! `editor-store.ts`. Frames may extend beyond the source image; nothing is
//! clamped to the canvas.

use crate::geometry::{FrameRect, Point};
use crate::js_round;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CropAspectRatioPreset {
    #[serde(rename = "free")]
    Free,
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "2.35")]
    Cinema,
    #[serde(rename = "2:1")]
    TwoToOne,
    #[serde(rename = "1:2")]
    OneToTwo,
    #[serde(rename = "4:5")]
    FourToFive,
    #[serde(rename = "5:4")]
    FiveToFour,
    #[serde(rename = "3:2")]
    ThreeToTwo,
    #[serde(rename = "2:3")]
    TwoToThree,
    #[serde(rename = "16:9")]
    SixteenToNine,
    #[serde(rename = "9:16")]
    NineToSixteen,
}

impl CropAspectRatioPreset {
    /// Preset after a quarter turn of the frame; presets without a turned
    /// counterpart become free.
    pub fn rotated(self) -> Self {
        use CropAspectRatioPreset::*;
        match self {
            Free | Original | Cinema => Free,
            Square => Square,
            TwoToOne => OneToTwo,
            OneToTwo => TwoToOne,
            FourToFive => FiveToFour,
            FiveToFour => FourToFive,
            ThreeToTwo => TwoToThree,
            TwoToThree => ThreeToTwo,
            SixteenToNine => NineToSixteen,
            NineToSixteen => SixteenToNine,
        }
    }
}

/// Picker order and labels.
pub const CROP_ASPECT_RATIO_OPTIONS: [(CropAspectRatioPreset, &str); 12] = [
    (CropAspectRatioPreset::Free, "Free"),
    (CropAspectRatioPreset::Original, "Original"),
    (CropAspectRatioPreset::Square, "1:1"),
    (CropAspectRatioPreset::Cinema, "2.35"),
    (CropAspectRatioPreset::TwoToOne, "2:1"),
    (CropAspectRatioPreset::OneToTwo, "1:2"),
    (CropAspectRatioPreset::FourToFive, "4:5"),
    (CropAspectRatioPreset::FiveToFour, "5:4"),
    (CropAspectRatioPreset::ThreeToTwo, "3:2"),
    (CropAspectRatioPreset::TwoToThree, "2:3"),
    (CropAspectRatioPreset::SixteenToNine, "16:9"),
    (CropAspectRatioPreset::NineToSixteen, "9:16"),
];

/// Width / height ratio for a preset; `None` means unconstrained.
pub fn resolve_crop_aspect_ratio(
    preset: CropAspectRatioPreset,
    canvas_width: f64,
    canvas_height: f64,
) -> Option<f64> {
    use CropAspectRatioPreset::*;
    match preset {
        Free => None,
        Original if canvas_width <= 0.0 || canvas_height <= 0.0 => None,
        Original => Some(canvas_width / canvas_height),
        Square => Some(1.0),
        Cinema => Some(2.35),
        TwoToOne => Some(2.0),
        OneToTwo => Some(1.0 / 2.0),
        FourToFive => Some(4.0 / 5.0),
        FiveToFour => Some(5.0 / 4.0),
        ThreeToTwo => Some(3.0 / 2.0),
        TwoToThree => Some(2.0 / 3.0),
        SixteenToNine => Some(16.0 / 9.0),
        NineToSixteen => Some(9.0 / 16.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrameResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl FrameResizeHandle {
    pub fn moves_left_edge(self) -> bool {
        matches!(self, Self::TopLeft | Self::Left | Self::BottomLeft)
    }
    pub fn moves_right_edge(self) -> bool {
        matches!(self, Self::TopRight | Self::Right | Self::BottomRight)
    }
    pub fn moves_top_edge(self) -> bool {
        matches!(self, Self::TopLeft | Self::Top | Self::TopRight)
    }
    pub fn moves_bottom_edge(self) -> bool {
        matches!(self, Self::BottomLeft | Self::Bottom | Self::BottomRight)
    }
}

pub fn full_canvas_frame(width: f64, height: f64) -> FrameRect {
    FrameRect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    }
}

/// Round to integer pixels with a minimum 1px extent (origin/extent not clamped).
pub fn normalize_frame_rect(rect: FrameRect) -> FrameRect {
    FrameRect {
        x: js_round(rect.x),
        y: js_round(rect.y),
        width: js_round(rect.width).max(1.0),
        height: js_round(rect.height).max(1.0),
    }
}

pub fn frame_from_edges(left: f64, top: f64, right: f64, bottom: f64) -> FrameRect {
    FrameRect {
        x: js_round(left),
        y: js_round(top),
        width: js_round(right - left).max(1.0),
        height: js_round(bottom - top).max(1.0),
    }
}

/// Free resize by dragging `handle`; deltas in source-image pixels.
pub fn resize_frame_from_handle(
    start: FrameRect,
    handle: FrameResizeHandle,
    delta_x: f64,
    delta_y: f64,
) -> FrameRect {
    let mut left = start.x;
    let mut top = start.y;
    let mut right = start.x + start.width;
    let mut bottom = start.y + start.height;
    if handle.moves_left_edge() {
        left = (left + delta_x).min(right - 1.0);
    }
    if handle.moves_right_edge() {
        right = (right + delta_x).max(left + 1.0);
    }
    if handle.moves_top_edge() {
        top = (top + delta_y).min(bottom - 1.0);
    }
    if handle.moves_bottom_edge() {
        bottom = (bottom + delta_y).max(top + 1.0);
    }
    frame_from_edges(left, top, right, bottom)
}

/// Resize preserving `ratio` (width / height). The side opposite the handle
/// stays anchored; edge drags grow symmetrically on the perpendicular axis;
/// corner drags follow whichever dimension changed more.
pub fn constrain_frame_to_aspect_ratio(
    start: FrameRect,
    handle: FrameResizeHandle,
    delta_x: f64,
    delta_y: f64,
    ratio: f64,
) -> FrameRect {
    assert!(ratio > 0.0, "frame aspect ratio must be positive");
    let free = resize_frame_from_handle(start, handle, delta_x, delta_y);
    let by_width = match handle {
        FrameResizeHandle::Top | FrameResizeHandle::Bottom => false,
        FrameResizeHandle::Left | FrameResizeHandle::Right => true,
        _ => {
            (free.width - start.width).abs() >= (free.height - start.height).abs() * ratio
        }
    };
    let (width, height) = if by_width {
        (free.width, free.width / ratio)
    } else {
        (free.height * ratio, free.height)
    };
    let width = js_round(width).max(1.0);
    let height = js_round(height).max(1.0);

    let x = if handle.moves_left_edge() {
        start.x + start.width - width
    } else if handle.moves_right_edge() {
        start.x
    } else {
        start.x + start.width * 0.5 - width * 0.5
    };
    let y = if handle.moves_top_edge() {
        start.y + start.height - height
    } else if handle.moves_bottom_edge() {
        start.y
    } else {
        start.y + start.height * 0.5 - height * 0.5
    };
    FrameRect {
        x: js_round(x),
        y: js_round(y),
        width,
        height,
    }
}

/// Largest frame of `ratio` inside `frame`, keeping its center.
pub fn fit_frame_to_aspect_ratio(frame: FrameRect, ratio: f64) -> FrameRect {
    assert!(ratio > 0.0, "frame aspect ratio must be positive");
    let (width, height) = if frame.width / frame.height >= ratio {
        (frame.height * ratio, frame.height)
    } else {
        (frame.width, frame.width / ratio)
    };
    let width = js_round(width).max(1.0);
    let height = js_round(height).max(1.0);
    FrameRect {
        x: js_round(frame.x + frame.width * 0.5 - width * 0.5),
        y: js_round(frame.y + frame.height * 0.5 - height * 0.5),
        width,
        height,
    }
}

impl FrameResizeHandle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    /// Position of the handle on `frame`'s outline.
    pub fn point(self, frame: FrameRect) -> Point {
        let x = if self.moves_left_edge() {
            frame.x
        } else if self.moves_right_edge() {
            frame.x + frame.width
        } else {
            frame.x + frame.width * 0.5
        };
        let y = if self.moves_top_edge() {
            frame.y
        } else if self.moves_bottom_edge() {
            frame.y + frame.height
        } else {
            frame.y + frame.height * 0.5
        };
        Point { x, y }
    }
}

/// Frame after dragging `handle` by `(delta_x, delta_y)` source pixels, keeping
/// `ratio` (width / height) when given.
pub fn drag_frame_handle(
    start: FrameRect,
    handle: FrameResizeHandle,
    delta_x: f64,
    delta_y: f64,
    ratio: Option<f64>,
) -> FrameRect {
    match ratio {
        Some(ratio) => constrain_frame_to_aspect_ratio(start, handle, delta_x, delta_y, ratio),
        None => resize_frame_from_handle(start, handle, delta_x, delta_y),
    }
}

/// `frame` turned a quarter turn about its center (width and height swap).
pub fn rotate_frame_quarter(frame: FrameRect) -> FrameRect {
    normalize_frame_rect(FrameRect {
        x: frame.x + (frame.width - frame.height) * 0.5,
        y: frame.y + (frame.height - frame.width) * 0.5,
        width: frame.height,
        height: frame.width,
    })
}
