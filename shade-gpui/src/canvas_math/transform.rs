use super::types::{FitReference, Point, Size, ViewportCamera, WorldTransform};

/// Scale that makes the fit reference fill the screen at zoom = 1.
/// Degenerate screen or fit sizes yield 1 (TS behavior).
pub fn compute_fit_scale(screen: Size, fit: FitReference) -> f64 {
    if screen.width <= 0.0
        || screen.height <= 0.0
        || fit.width <= 0.0
        || fit.height <= 0.0
    {
        return 1.0;
    }
    (screen.width / fit.width).min(screen.height / fit.height)
}

pub fn build_transform(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
) -> WorldTransform {
    let scale = compute_fit_scale(screen, fit) * camera.zoom;
    WorldTransform {
        scale,
        dx: screen.width * 0.5 - camera.center_x * scale,
        dy: screen.height * 0.5 - camera.center_y * scale,
    }
}

impl WorldTransform {
    pub fn world_to_screen(&self, world: Point) -> Point {
        Point {
            x: world.x * self.scale + self.dx,
            y: world.y * self.scale + self.dy,
        }
    }

    pub fn screen_to_world(&self, screen: Point) -> Point {
        Point {
            x: (screen.x - self.dx) / self.scale,
            y: (screen.y - self.dy) / self.scale,
        }
    }
}

/// Clamp the camera center so panning stays within the fit reference; a
/// dimension smaller than the viewport is centered.
pub fn clamp_camera(
    zoom: f64,
    center_x: f64,
    center_y: f64,
    screen: Size,
    fit: FitReference,
) -> ViewportCamera {
    let image_scale = compute_fit_scale(screen, fit) * zoom;
    let vis_w = screen.width / image_scale;
    let vis_h = screen.height / image_scale;
    let center_x = if vis_w >= fit.width {
        fit.x + fit.width * 0.5
    } else {
        center_x
            .min(fit.x + fit.width - vis_w * 0.5)
            .max(fit.x + vis_w * 0.5)
    };
    let center_y = if vis_h >= fit.height {
        fit.y + fit.height * 0.5
    } else {
        center_y
            .min(fit.y + fit.height - vis_h * 0.5)
            .max(fit.y + vis_h * 0.5)
    };
    ViewportCamera {
        center_x,
        center_y,
        zoom,
    }
}
