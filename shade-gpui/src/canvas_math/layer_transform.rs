//! Image layer transform geometry from `Viewport.tsx`: the transformed layer
//! quad, hit testing, and the resize / rotate handle math. The renderer maps
//! `canvas = center + R(rotation) * S * (p - center) + t`, with `center` the
//! layer's (artboard-sized) box center.

use super::types::{Point, Rect};

pub const IMAGE_MIN_SCALE: f64 = 0.02;
/// Screen distance of the rotation handle below the bottom edge.
pub const ROTATE_HANDLE_OFFSET: f64 = 30.0;
/// Shift-snapped rotation step (5 degrees).
pub const ROTATION_SNAP_STEP: f64 = std::f64::consts::PI / 36.0;
/// Screen-pixel hit radius of transform handles.
pub const HANDLE_HIT_RADIUS: f64 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageTransform {
    pub tx: f64,
    pub ty: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub rotation: f64,
}

impl ImageTransform {
    pub const IDENTITY: Self = Self {
        tx: 0.0,
        ty: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotation: 0.0,
    };

    /// Map a point of the untransformed `width x height` layer box into
    /// artboard coordinates.
    pub fn apply(&self, width: f64, height: f64, point: Point) -> Point {
        let (cx, cy) = (width * 0.5, height * 0.5);
        let (sin, cos) = self.rotation.sin_cos();
        let ux = (point.x - cx) * self.scale_x;
        let uy = (point.y - cy) * self.scale_y;
        Point {
            x: cx + ux * cos - uy * sin + self.tx,
            y: cy + ux * sin + uy * cos + self.ty,
        }
    }

    /// Corners (top-left, top-right, bottom-right, bottom-left) in artboard coordinates.
    pub fn quad(&self, width: f64, height: f64) -> [Point; 4] {
        [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
            .map(|(x, y)| self.apply(width, height, Point { x, y }))
    }

    pub fn center(&self, width: f64, height: f64) -> Point {
        Point {
            x: width * 0.5 + self.tx,
            y: height * 0.5 + self.ty,
        }
    }

    /// Axis-aligned bounds of the transformed layer box.
    pub fn bounds(&self, width: f64, height: f64) -> Rect {
        bounds_from_points(&self.quad(width, height))
    }
}

/// Corner handles of the transformed quad, in [`ImageTransform::quad`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerHandle {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

impl CornerHandle {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

pub fn bounds_from_points(points: &[Point]) -> Rect {
    assert!(!points.is_empty(), "bounds of no points");
    let min_x = points.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    let max_x = points.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let min_y = points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let max_y = points.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    Rect {
        x: min_x,
        y: min_y,
        width: max_x - min_x,
        height: max_y - min_y,
    }
}

pub fn point_in_convex_quad(point: Point, corners: &[Point; 4]) -> bool {
    let mut sign = 0.0;
    for i in 0..4 {
        let a = corners[i];
        let b = corners[(i + 1) % 4];
        let cross = (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x);
        if cross.abs() < 0.001 {
            continue;
        }
        let next = cross.signum();
        if sign != 0.0 && next != sign {
            return false;
        }
        sign = next;
    }
    true
}

/// Rotation handle of a quad given in screen coordinates: `(anchor, handle)`,
/// the bottom-edge midpoint and the handle pushed along the edge's outward normal.
pub fn rotate_handle(corners: &[Point; 4], center: Point) -> (Point, Point) {
    let anchor = Point {
        x: (corners[2].x + corners[3].x) * 0.5,
        y: (corners[2].y + corners[3].y) * 0.5,
    };
    let mut nx = -(corners[3].y - corners[2].y);
    let mut ny = corners[3].x - corners[2].x;
    let len = nx.hypot(ny);
    if len > 0.0 {
        nx /= len;
        ny /= len;
    }
    if (anchor.x - center.x) * nx + (anchor.y - center.y) * ny < 0.0 {
        nx = -nx;
        ny = -ny;
    }
    (
        anchor,
        Point {
            x: anchor.x + nx * ROTATE_HANDLE_OFFSET,
            y: anchor.y + ny * ROTATE_HANDLE_OFFSET,
        },
    )
}

/// Scale `origin` so the dragged corner follows `point` (artboard coordinates);
/// `preserve_aspect` keeps scale_x == scale_y.
pub fn resize_from_corner(
    handle: CornerHandle,
    origin: ImageTransform,
    width: f64,
    height: f64,
    point: Point,
    preserve_aspect: bool,
) -> ImageTransform {
    assert!(width > 0.0 && height > 0.0, "layer box must have an area");
    let center = origin.center(width, height);
    let dx = point.x - center.x;
    let dy = point.y - center.y;
    let (sin, cos) = origin.rotation.sin_cos();
    let local_x = dx * cos + dy * sin;
    let local_y = -dx * sin + dy * cos;
    let base_x = match handle {
        CornerHandle::TopLeft | CornerHandle::BottomLeft => -width * 0.5,
        CornerHandle::TopRight | CornerHandle::BottomRight => width * 0.5,
    };
    let base_y = match handle {
        CornerHandle::TopLeft | CornerHandle::TopRight => -height * 0.5,
        CornerHandle::BottomLeft | CornerHandle::BottomRight => height * 0.5,
    };
    let mut scale_x = (local_x / base_x).max(IMAGE_MIN_SCALE);
    let mut scale_y = (local_y / base_y).max(IMAGE_MIN_SCALE);
    if preserve_aspect {
        let uniform = scale_x.max(scale_y);
        scale_x = uniform;
        scale_y = uniform;
    }
    ImageTransform {
        scale_x,
        scale_y,
        ..origin
    }
}

/// Rotation after dragging the rotate handle from `start_angle` to `angle`
/// (radians around the layer center); `snap` rounds to [`ROTATION_SNAP_STEP`].
pub fn rotate_by(
    origin: ImageTransform,
    start_angle: f64,
    angle: f64,
    snap: bool,
) -> ImageTransform {
    let rotation = origin.rotation + (angle - start_angle);
    ImageTransform {
        rotation: if snap {
            (rotation / ROTATION_SNAP_STEP).round() * ROTATION_SNAP_STEP
        } else {
            rotation
        },
        ..origin
    }
}

/// Rotate the layer by `angle` radians about `pivot` (artboard coordinates).
pub fn rotate_about(t: ImageTransform, width: f64, height: f64, pivot: Point, angle: f64) -> ImageTransform {
    let center = t.center(width, height);
    let (sin, cos) = angle.sin_cos();
    let (dx, dy) = (center.x - pivot.x, center.y - pivot.y);
    ImageTransform {
        tx: pivot.x + dx * cos - dy * sin - width * 0.5,
        ty: pivot.y + dx * sin + dy * cos - height * 0.5,
        rotation: t.rotation + angle,
        ..t
    }
}

/// Mirror the layer across the vertical (`horizontal == true`) or horizontal
/// line through `pivot` (artboard coordinates). A mirror turns the rotation
/// the other way: `F·R(θ) = R(-θ)·F`.
pub fn mirror_about(t: ImageTransform, width: f64, height: f64, pivot: Point, horizontal: bool) -> ImageTransform {
    let center = t.center(width, height);
    match horizontal {
        true => ImageTransform {
            tx: 2.0 * pivot.x - center.x - width * 0.5,
            scale_x: -t.scale_x,
            rotation: -t.rotation,
            ..t
        },
        false => ImageTransform {
            ty: 2.0 * pivot.y - center.y - height * 0.5,
            scale_y: -t.scale_y,
            rotation: -t.rotation,
            ..t
        },
    }
}

/// Part of `rotation` beyond its nearest quarter turn, in `[-45°, 45°]`
/// (the crop tool's straighten angle).
pub fn straighten_angle(rotation: f64) -> f64 {
    let quarter = std::f64::consts::FRAC_PI_2;
    rotation - (rotation / quarter).round() * quarter
}
