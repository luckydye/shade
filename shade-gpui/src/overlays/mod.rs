//! Viewport overlays: interactive chrome drawn over the artboards (crop
//! frame, image transform handles, snap guides; masks, brush and text plug in
//! the same way).
//!
//! An overlay is a stateless unit struct implementing [`Overlay`] and listed
//! in [`OVERLAYS`]. Its gesture state lives in the store (e.g.
//! `Store::canvas.frame_drag`), its geometry in `crate::canvas_math`.
//! - Pointer presses are offered to the overlays in list order (left button
//!   only); the first to return `true` owns the gesture and receives every
//!   move and the release, even outside the viewport. Unclaimed presses pan.
//! - Painting runs in list order on top of the artboards, in window
//!   coordinates (`OverlayView::window`).
//! - `elements` returns GPUI elements positioned over the viewport (use
//!   [`anchor`] to pin them to artboard coordinates); they are children of
//!   the viewport, so give them `.block_mouse_except_scroll()` when they take
//!   clicks (scrolling over them still pans the viewport).
//! - Each overlay checks `store.canvas.tool` itself.

pub mod anchor;
pub mod brush;
pub mod frame;
pub mod gradient_mask;
pub mod mask_overlay;
pub mod snap;
pub mod subject;
pub mod text;
pub mod transform;
pub mod white_balance;

use gpui::{App, Context, CursorStyle, Modifiers, MouseButton, Pixels, Window};
use crate::canvas_math::types::{Point, Rect, Size, WorldTransform};

use crate::store::Store;

pub trait Overlay: Sync {
    /// A press inside the viewport; return `true` to own the gesture.
    fn pointer_down(
        &self,
        _store: &mut Store,
        _view: &OverlayView,
        _pointer: &Pointer,
        _cx: &mut Context<Store>,
    ) -> bool {
        false
    }
    /// A move during this overlay's gesture.
    fn pointer_move(
        &self,
        _store: &mut Store,
        _view: &OverlayView,
        _pointer: &Pointer,
        _cx: &mut Context<Store>,
    ) {
    }
    /// The release ending this overlay's gesture.
    fn pointer_up(
        &self,
        _store: &mut Store,
        _view: &OverlayView,
        _pointer: &Pointer,
        _cx: &mut Context<Store>,
    ) {
    }
    /// Cursor while hovering `position` (viewport-local) with no gesture running.
    fn cursor(
        &self,
        _store: &Store,
        _view: &OverlayView,
        _position: Point,
    ) -> Option<CursorStyle> {
        None
    }
    fn paint(
        &self,
        _store: &Store,
        _view: &OverlayView,
        _window: &mut Window,
        _cx: &App,
    ) {
    }
}

/// Registered overlays, in press-priority and paint order.
pub static OVERLAYS: &[&dyn Overlay] = &[
    &white_balance::WhiteBalancePickerOverlay,
    &text::TextOverlay,
    &mask_overlay::MaskOverlayPainter,
    &brush::BrushOverlay,
    &subject::SubjectOverlay,
    &gradient_mask::GradientMaskOverlay,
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
    /// A finger rather than a mouse: handles are hit from farther away.
    pub touch: bool,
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
    /// World units per artboard-local unit of the selected artboard.
    pub artboard_scale: f64,
}

impl OverlayView {
    /// Artboard-local units -> viewport-local pixels.
    pub fn scale(&self) -> f64 {
        self.transform.scale * self.artboard_scale
    }

    /// Artboard-local point -> viewport-local pixels.
    pub fn to_screen(&self, point: Point) -> Point {
        self.transform.world_to_screen(Point {
            x: self.artboard.x + point.x * self.artboard_scale,
            y: self.artboard.y + point.y * self.artboard_scale,
        })
    }

    /// Viewport-local pixels -> artboard-local point.
    pub fn to_artboard(&self, point: Point) -> Point {
        let world = self.transform.screen_to_world(point);
        Point {
            x: (world.x - self.artboard.x) / self.artboard_scale,
            y: (world.y - self.artboard.y) / self.artboard_scale,
        }
    }

    /// Artboard-local -> viewport-local pixels as a `WorldTransform`.
    pub fn artboard_transform(&self) -> WorldTransform {
        let t = self.transform;
        let scale = self.scale();
        WorldTransform {
            scale,
            dx: t.dx + self.artboard.x * t.scale,
            dy: t.dy + self.artboard.y * t.scale,
        }
    }

    /// Artboard-local rect -> viewport-local rect.
    pub fn rect_to_screen(&self, rect: Rect) -> Rect {
        let top_left = self.to_screen(Point {
            x: rect.x,
            y: rect.y,
        });
        Rect {
            x: top_left.x,
            y: top_left.y,
            width: rect.width * self.scale(),
            height: rect.height * self.scale(),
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
            self.window(Point {
                x: rect.x,
                y: rect.y,
            }),
            gpui::size(gpui::px(rect.width as f32), gpui::px(rect.height as f32)),
        )
    }
}

/// Stroke the polyline `points` (viewport-local), closing it when `closed`.
pub fn stroke(
    view: &OverlayView,
    points: &[Point],
    closed: bool,
    width: f32,
    dash: Option<f32>,
    color: gpui::Hsla,
    window: &mut Window,
) {
    let mut builder = gpui::PathBuilder::stroke(gpui::px(width));
    if let Some(dash) = dash {
        builder = builder.dash_array(&[gpui::px(dash), gpui::px(dash)]);
    }
    let points: Vec<_> = points.iter().map(|&p| view.window(p)).collect();
    builder.add_polygon(&points, closed);
    let path = builder.build().expect("stroke path is valid");
    window.paint_path(path, color);
}

/// A `size`-pixel square handle centered on `point` (viewport-local).
pub fn handle(
    view: &OverlayView,
    point: Point,
    size: f64,
    color: gpui::Hsla,
    window: &mut Window,
) {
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

/// Circle outline of `radius` around `center` (viewport-local).
pub fn ring(
    view: &OverlayView,
    center: Point,
    radius: f64,
    width: f64,
    color: gpui::Hsla,
    border: gpui::BorderStyle,
    window: &mut Window,
) {
    let r = radius + width / 2.0;
    window.paint_quad(gpui::quad(
        view.window_bounds(Rect {
            x: center.x - r,
            y: center.y - r,
            width: r * 2.0,
            height: r * 2.0,
        }),
        gpui::px(r as f32),
        gpui::transparent_black(),
        gpui::px(width as f32),
        color,
        border,
    ));
}

/// Filled circle of `radius` around `center` (viewport-local).
pub fn disc(
    view: &OverlayView,
    center: Point,
    radius: f64,
    color: gpui::Hsla,
    window: &mut Window,
) {
    window.paint_quad(
        gpui::fill(
            view.window_bounds(Rect {
                x: center.x - radius,
                y: center.y - radius,
                width: radius * 2.0,
                height: radius * 2.0,
            }),
            color,
        )
        .corner_radii(gpui::px(radius as f32)),
    );
}

pub fn rgba(color: crate::canvas_math::types::Color) -> gpui::Hsla {
    gpui::Rgba {
        r: color[0],
        g: color[1],
        b: color[2],
        a: color[3],
    }
    .into()
}
