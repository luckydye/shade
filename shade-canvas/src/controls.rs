//! Camera pan / zoom / pinch math from `viewport-controls.ts` (no event wiring).

use crate::transform::{build_transform, compute_fit_scale};
use crate::types::{FitReference, Point, Size, ViewportCamera};

pub const DEFAULT_WHEEL_ZOOM_SPEED: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoomLimits {
    pub min_zoom: f64,
    pub max_zoom: f64,
}

impl Default for ZoomLimits {
    fn default() -> Self {
        Self {
            min_zoom: 0.2,
            max_zoom: 20.0,
        }
    }
}

pub fn pan_camera_by_screen_delta(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    dx_px: f64,
    dy_px: f64,
) -> ViewportCamera {
    let scale = build_transform(camera, screen, fit).scale;
    ViewportCamera {
        zoom: camera.zoom,
        center_x: camera.center_x + dx_px / scale,
        center_y: camera.center_y + dy_px / scale,
    }
}

/// Zoom to `zoom` (clamped to `limits`) keeping the world point under `anchor` fixed.
pub fn zoom_camera_at_point(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    anchor: Point,
    zoom: f64,
    limits: ZoomLimits,
) -> ViewportCamera {
    let world = build_transform(camera, screen, fit).screen_to_world(anchor);
    let next_zoom = limits.min_zoom.max(limits.max_zoom.min(zoom));
    let new_scale = compute_fit_scale(screen, fit) * next_zoom;
    ViewportCamera {
        zoom: next_zoom,
        center_x: world.x - (anchor.x - screen.width / 2.0) / new_scale,
        center_y: world.y - (anchor.y - screen.height / 2.0) / new_scale,
    }
}

/// Wheel: zoom about the pointer when ctrl/meta is held, otherwise pan.
#[allow(clippy::too_many_arguments)]
pub fn wheel_camera(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    pointer: Point,
    delta_x: f64,
    delta_y: f64,
    zoom_modifier: bool,
    wheel_zoom_speed: f64,
    limits: ZoomLimits,
) -> ViewportCamera {
    if zoom_modifier {
        let zoom = camera.zoom * (-delta_y * wheel_zoom_speed).exp();
        zoom_camera_at_point(camera, screen, fit, pointer, zoom, limits)
    } else {
        pan_camera_by_screen_delta(camera, screen, fit, delta_x, delta_y)
    }
}

/// Two-finger pan + pinch state, seeded when the second touch begins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchGesture {
    pub center: Point,
    pub distance: f64,
    pub zoom: f64,
}

impl TouchGesture {
    pub fn from_pointers(a: Point, b: Point, zoom: f64) -> Self {
        Self {
            center: Point {
                x: (a.x + b.x) / 2.0,
                y: (a.y + b.y) / 2.0,
            },
            distance: (a.x - b.x).hypot(a.y - b.y),
            zoom,
        }
    }

    /// Apply a move of the two tracked pointers; returns the new camera and
    /// advances the gesture state.
    pub fn update(
        &mut self,
        camera: ViewportCamera,
        screen: Size,
        fit: FitReference,
        a: Point,
        b: Point,
        limits: ZoomLimits,
    ) -> ViewportCamera {
        let next = Self::from_pointers(a, b, self.zoom);
        let panned = pan_camera_by_screen_delta(
            camera,
            screen,
            fit,
            self.center.x - next.center.x,
            self.center.y - next.center.y,
        );
        let zoomed = zoom_camera_at_point(
            panned,
            screen,
            fit,
            next.center,
            self.zoom * (next.distance / self.distance),
            limits,
        );
        *self = Self {
            zoom: zoomed.zoom,
            ..next
        };
        zoomed
    }
}
