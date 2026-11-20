//! Editor viewport math from `use-open-image.ts`: zoom limits, wheel/pinch
//! zoom, visible region and preview / backdrop render specs. The fit reference
//! is the stable source image bounds (not the output frame).

use crate::controls::{zoom_camera_at_point, ZoomLimits};
use crate::js_round;
use crate::transform::compute_fit_scale;
use crate::types::{
    Artboard, FitReference, FrameRect, Point, Rect, Size, ViewportCamera,
};
use serde::{Deserialize, Serialize};

pub const INTERACTIVE_SCALE: f64 = 0.33;
pub const MIN_ZOOM: f64 = 0.1;
/// Maximum on-screen pixels per image pixel.
pub const MAX_IMAGE_SCALE: f64 = 8.0;
pub const WHEEL_ZOOM_SENSITIVITY: f64 = 0.001;
pub const PINCH_ZOOM_SENSITIVITY: f64 = 0.0005;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewQuality {
    Interactive,
    Final,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportSpec {
    pub target_width: u32,
    pub target_height: u32,
    pub crop: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibleRegion {
    pub screen_width: f64,
    pub screen_height: f64,
    /// Visible part of the fit reference in image coordinates.
    pub crop: Rect,
}

pub fn has_area(size: Size, fit: FitReference) -> bool {
    size.width > 0.0 && size.height > 0.0 && fit.width > 0.0 && fit.height > 0.0
}

pub fn viewport_zoom_limits(screen: Size, fit: FitReference) -> ZoomLimits {
    ZoomLimits {
        min_zoom: MIN_ZOOM,
        max_zoom: (MAX_IMAGE_SCALE / compute_fit_scale(screen, fit)).max(1.0),
    }
}

pub fn clamp_viewport_zoom(screen: Size, fit: FitReference, zoom: f64) -> f64 {
    let limits = viewport_zoom_limits(screen, fit);
    limits.min_zoom.max(limits.max_zoom.min(zoom))
}

/// Zoom multiplier that keeps `absolute_scale` (screen px per image px) when
/// switching to a fit reference of different size.
pub fn zoom_for_absolute_scale(
    screen: Size,
    fit: FitReference,
    absolute_scale: f64,
) -> f64 {
    clamp_viewport_zoom(screen, fit, absolute_scale / compute_fit_scale(screen, fit))
}

pub fn viewport_zoom_percent(screen: Size, fit: FitReference, zoom: f64) -> Option<f64> {
    has_area(screen, fit).then(|| js_round(compute_fit_scale(screen, fit) * zoom * 100.0))
}

/// `fit` with artboard-local units instead of world units: the view scale
/// this yields is screen pixels per image pixel.
pub fn fit_in_local_units(fit: FitReference, artboard: Artboard) -> FitReference {
    let scale = artboard.world_scale();
    Rect {
        width: fit.width / scale,
        height: fit.height / scale,
        ..fit
    }
}

/// Zoom limits of an artboard shown at `fit`: the maximum keeps at most
/// [`MAX_IMAGE_SCALE`] screen pixels per image pixel.
pub fn artboard_zoom_limits(screen: Size, fit: FitReference, artboard: Artboard) -> ZoomLimits {
    viewport_zoom_limits(screen, fit_in_local_units(fit, artboard))
}

pub fn reset_viewport_camera(fit: FitReference) -> ViewportCamera {
    ViewportCamera {
        zoom: 1.0,
        center_x: fit.x + fit.width * 0.5,
        center_y: fit.y + fit.height * 0.5,
    }
}

/// Wheel / pinch zoom about `anchor` (screen px). `None` without a loaded
/// image or screen (TS no-op).
pub fn zoom_viewport(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    delta: f64,
    pinch: bool,
    anchor: Point,
) -> Option<ViewportCamera> {
    if fit.width <= 0.0 || screen.width <= 0.0 || screen.height <= 0.0 {
        return None;
    }
    let sensitivity = if pinch {
        PINCH_ZOOM_SENSITIVITY
    } else {
        WHEEL_ZOOM_SENSITIVITY
    };
    let zoom = camera.zoom * (-delta * sensitivity).exp();
    Some(zoom_camera_at_point(
        camera,
        screen,
        fit,
        anchor,
        zoom,
        viewport_zoom_limits(screen, fit),
    ))
}

/// Largest integer size with the image aspect inside the container; 0x0 when degenerate.
pub fn fit_preview_size(container: Size, image: Size) -> Size {
    if container.width <= 0.0
        || container.height <= 0.0
        || image.width <= 0.0
        || image.height <= 0.0
    {
        return Size {
            width: 0.0,
            height: 0.0,
        };
    }
    let scale = (container.width / image.width).min(container.height / image.height);
    Size {
        width: (image.width * scale).floor().max(1.0),
        height: (image.height * scale).floor().max(1.0),
    }
}

pub fn visible_region(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
) -> Option<VisibleRegion> {
    visible_region_in(camera, screen, fit, fit)
}

/// Visible part of `bounds` (image coordinates) under the camera framed by
/// `fit`. Lets the render region differ from the fit reference, e.g. an output
/// frame that extends beyond the source image.
pub fn visible_region_in(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    bounds: Rect,
) -> Option<VisibleRegion> {
    if !has_area(screen, fit) || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return None;
    }
    let scale = compute_fit_scale(screen, fit) * camera.zoom;
    let image_x = screen.width * 0.5 - (camera.center_x - bounds.x) * scale;
    let image_y = screen.height * 0.5 - (camera.center_y - bounds.y) * scale;
    let left = image_x.max(0.0);
    let top = image_y.max(0.0);
    let right = screen.width.min(image_x + bounds.width * scale);
    let bottom = screen.height.min(image_y + bounds.height * scale);
    if right <= left || bottom <= top {
        return None;
    }
    Some(VisibleRegion {
        screen_width: right - left,
        screen_height: bottom - top,
        crop: Rect {
            x: bounds.x + (left - image_x) / scale,
            y: bounds.y + (top - image_y) / scale,
            width: (right - left) / scale,
            height: (bottom - top) / scale,
        },
    })
}

pub fn quality_pixel_ratio(device_pixel_ratio: f64, quality: PreviewQuality) -> f64 {
    assert!(
        device_pixel_ratio > 0.0,
        "device pixel ratio must be positive"
    );
    device_pixel_ratio
        * if quality == PreviewQuality::Interactive {
            INTERACTIVE_SCALE
        } else {
            1.0
        }
}

/// High-resolution render of the visible region.
pub fn preview_spec(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    device_pixel_ratio: f64,
    quality: PreviewQuality,
) -> Option<ViewportSpec> {
    preview_spec_in(camera, screen, fit, fit, device_pixel_ratio, quality)
}

/// High-resolution render of the visible part of `bounds` (see [`visible_region_in`]).
pub fn preview_spec_in(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    bounds: Rect,
    device_pixel_ratio: f64,
    quality: PreviewQuality,
) -> Option<ViewportSpec> {
    let visible = visible_region_in(camera, screen, fit, bounds)?;
    let dpr = quality_pixel_ratio(device_pixel_ratio, quality);
    Some(ViewportSpec {
        target_width: js_round(visible.screen_width * dpr).max(1.0) as u32,
        target_height: js_round(visible.screen_height * dpr).max(1.0) as u32,
        crop: visible.crop,
    })
}

/// Low-resolution render of the whole committed output `frame`, shown beneath
/// the preview while panning/zooming.
pub fn backdrop_spec(
    frame: FrameRect,
    screen: Size,
    canvas: Size,
    device_pixel_ratio: f64,
    quality: PreviewQuality,
) -> Option<ViewportSpec> {
    if canvas.width <= 0.0 || canvas.height <= 0.0 {
        return None;
    }
    let dpr = quality_pixel_ratio(device_pixel_ratio, quality);
    let fitted = fit_preview_size(
        Size {
            width: screen.width * dpr,
            height: screen.height * dpr,
        },
        Size {
            width: frame.width,
            height: frame.height,
        },
    );
    (fitted.width > 0.0 && fitted.height > 0.0).then_some(ViewportSpec {
        target_width: fitted.width as u32,
        target_height: fitted.height as u32,
        crop: frame,
    })
}

/// Horizontal gap between artboards laid out side by side.
pub const ARTBOARD_GAP: f64 = 96.0;

/// World x of an artboard appended to the right of `artboards`.
pub fn next_artboard_world_x(artboards: &[Artboard]) -> f64 {
    artboards
        .iter()
        .map(|artboard| artboard.world_x + artboard.world_width() + ARTBOARD_GAP)
        .fold(0.0, f64::max)
}

/// Smallest rect containing both `a` and `b`.
pub fn rect_union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}
