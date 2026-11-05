//! Viewport overlays: interactive chrome drawn over the artboards (crop
//! frame, image transform handles, snap guides; masks, brush and text plug in
//! the same way).
//!
//! An overlay is a stateless unit struct implementing [`Overlay`] and listed
//! in [`OVERLAYS`]. Its gesture state lives in the store (e.g.
//! `Store::canvas.frame_drag`), its geometry in `shade-canvas`.
//! - Pointer presses are offered to the overlays in list order (left button
//!   only); the first to return `true` owns the gesture and receives every
//!   move and the release, even outside the viewport. Unclaimed presses pan.
//! - Painting runs in list order on top of the artboards, in window
//!   coordinates (`OverlayView::window`).
//! - `elements` returns GPUI elements positioned over the viewport (use
//!   [`anchor`] to pin them to artboard coordinates); they are children of
//!   the viewport, so give them `.occlude()` when they take clicks.
//! - Each overlay checks `store.canvas.tool` itself.

pub mod anchor;
pub mod frame;
pub mod snap;
pub mod transform;

use gpui::{AnyElement, App, CursorStyle, Context, Entity, Modifiers, MouseButton, Pixels, Window};
use shade_canvas::types::{Point, Rect, Size, WorldTransform};

use crate::store::Store;

pub trait Overlay: Sync {
    /// A press inside the viewport; return `true` to own the gesture.
    fn pointer_down(&self, _store: &mut Store, _view: &OverlayView, _pointer: &Pointer, _cx: &mut Context<Store>) -> bool {
        false
    }
    /// A move during this overlay's gesture.
    fn pointer_move(&self, _store: &mut Store, _view: &OverlayView, _pointer: &Pointer, _cx: &mut Context<Store>) {}
    /// The release ending this overlay's gesture.
    fn pointer_up(&self, _store: &mut Store, _view: &OverlayView, _pointer: &Pointer, _cx: &mut Context<Store>) {}
    /// Cursor while hovering `position` (viewport-local) with no gesture running.
    fn cursor(&self, _store: &Store, _view: &OverlayView, _position: Point) -> Option<CursorStyle> {
        None
    }
    fn paint(&self, _store: &Store, _view: &OverlayView, _window: &mut Window, _cx: &App) {}
    fn elements(&self, _store: &Store, _view: &OverlayView, _entity: &Entity<Store>, _cx: &App) -> Vec<AnyElement> {
        Vec::new()
    }
}

/// Registered overlays, in press-priority and paint order.
pub static OVERLAYS: &[&dyn Overlay] = &[
    &transform::ImageTransformOverlay,
    &frame::FrameOverlay,
    &snap::SnapGuideOverlay,
];

/// A pointer event in viewport-local pixels.
#[derive(Clone, Copy, Debug)]
pub struct Pointer {
    pub position: Point,
    pub button: MouseButton,
    pub modifiers: Modifiers,
    pub click_count: usize,
}

/// How the selected artboard maps onto the viewport this frame.
#[derive(Clone, Copy, Debug)]
pub struct OverlayView {
    /// World -> viewport-local pixels.
    pub transform: WorldTransform,
    pub screen: Size,
    /// Viewport origin in window pixels.
    pub origin: Point,
    /// World position of the selected artboard's origin.
    pub artboard: Point,
}

impl OverlayView {
    /// Artboard-local point -> viewport-local pixels.
    pub fn to_screen(&self, point: Point) -> Point {
        self.transform.world_to_screen(Point {
            x: point.x + self.artboard.x,
            y: point.y + self.artboard.y,
        })
    }

    /// Viewport-local pixels -> artboard-local point.
    pub fn to_artboard(&self, point: Point) -> Point {
        let world = self.transform.screen_to_world(point);
        Point {
            x: world.x - self.artboard.x,
            y: world.y - self.artboard.y,
        }
    }

    /// Artboard-local rect -> viewport-local rect.
    pub fn rect_to_screen(&self, rect: Rect) -> Rect {
        let top_left = self.to_screen(Point { x: rect.x, y: rect.y });
        Rect {
            x: top_left.x,
            y: top_left.y,
            width: rect.width * self.transform.scale,
            height: rect.height * self.transform.scale,
        }
    }

    /// Viewport-local point -> window pixels, for painting.
    pub fn window(&self, point: Point) -> gpui::Point<Pixels> {
        gpui::point(
            gpui::px((point.x + self.origin.x) as f32),
            gpui::px((point.y + self.origin.y) as f32),
        )
    }

    /// Viewport-local rect -> window bounds, for painting.
    pub fn window_bounds(&self, rect: Rect) -> gpui::Bounds<Pixels> {
        gpui::Bounds::new(
            self.window(Point { x: rect.x, y: rect.y }),
            gpui::size(gpui::px(rect.width as f32), gpui::px(rect.height as f32)),
        )
    }
}

/// Stroke the polyline `points` (viewport-local), closing it when `closed`.
pub fn stroke(view: &OverlayView, points: &[Point], closed: bool, width: f32, dash: Option<f32>, color: gpui::Hsla, window: &mut Window) {
    let mut builder = gpui::PathBuilder::stroke(gpui::px(width));
    if let Some(dash) = dash {
        builder = builder.dash_array(&[gpui::px(dash), gpui::px(dash)]);
    }
    let points: Vec<_> = points.iter().map(|&p| view.window(p)).collect();
    builder.add_polygon(&points, closed);
    let path = builder.build().expect("stroke path is valid");
    window.paint_path(path, color);
}

/// Fill the polygon `points` (viewport-local).
pub fn fill(view: &OverlayView, points: &[Point], color: gpui::Hsla, window: &mut Window) {
    let mut builder = gpui::PathBuilder::fill();
    let points: Vec<_> = points.iter().map(|&p| view.window(p)).collect();
    builder.add_polygon(&points, true);
    let path = builder.build().expect("fill path is valid");
    window.paint_path(path, color);
}

/// A `size`-pixel square handle centered on `point` (viewport-local).
pub fn handle(view: &OverlayView, point: Point, size: f64, color: gpui::Hsla, window: &mut Window) {
    window.paint_quad(gpui::fill(
        view.window_bounds(Rect {
            x: point.x - size * 0.5,
            y: point.y - size * 0.5,
            width: size,
            height: size,
        }),
        color,
    ));
}

pub fn rgba(color: shade_canvas::types::Color) -> gpui::Hsla {
    gpui::Rgba {
        r: color[0],
        g: color[1],
        b: color[2],
        a: color[3],
    }
    .into()
}
