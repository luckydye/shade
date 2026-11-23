//! Pin GPUI elements to artboard coordinates (port of
//! `shade-web/src/viewport/overlay-anchor.ts`). Elements keep their screen size
//! and only follow the anchor's position — right for control chrome such as
//! the artboard title or text quick controls.
//!
//! `anchor(view, rect, placement, offset, child)` returns an absolutely
//! positioned wrapper for the viewport's child list: `placement.anchor` is
//! the point on `rect` (fractions of its size), `placement.origin` the point
//! on the child that lands there (each 0, 0.5 or 1).

use gpui::{div, prelude::*, px, AnyElement, Div};
use crate::canvas_math::types::{Point, Rect};

use super::OverlayView;

/// Side of the invisible box the child is aligned in; larger than any chrome.
pub const ANCHOR_BOX: f64 = 4096.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub anchor: (f64, f64),
    pub origin: (f64, f64),
}

impl Placement {
    /// Above the rect, horizontally centered.
    pub const TOP: Self = Self {
        anchor: (0.5, 0.0),
        origin: (0.5, 1.0),
    };
    /// Below the rect, horizontally centered.
    pub const BOTTOM: Self = Self {
        anchor: (0.5, 1.0),
        origin: (0.5, 0.0),
    };
    /// Above the rect's top-left corner, left-aligned.
    pub const TOP_LEFT: Self = Self {
        anchor: (0.0, 0.0),
        origin: (0.0, 1.0),
    };
    /// Above the rect's top-right corner, right-aligned.
    pub const TOP_RIGHT: Self = Self {
        anchor: (1.0, 0.0),
        origin: (1.0, 1.0),
    };
    pub const CENTER: Self = Self {
        anchor: (0.5, 0.5),
        origin: (0.5, 0.5),
    };
}

/// Viewport-local point of `placement.anchor` on artboard-local `rect`.
pub fn anchor_point(view: &OverlayView, rect: Rect, placement: Placement) -> Point {
    view.to_screen(Point {
        x: rect.x + rect.width * placement.anchor.0,
        y: rect.y + rect.height * placement.anchor.1,
    })
}

/// Position `child` so its `placement.origin` sits on the anchor point of
/// `rect`, shifted by `offset` screen pixels.
pub fn anchor(
    view: &OverlayView,
    rect: Rect,
    placement: Placement,
    offset: Point,
    child: impl IntoElement,
) -> AnyElement {
    let at = anchor_point(view, rect, placement);
    anchor_at(
        Point {
            x: at.x + offset.x,
            y: at.y + offset.y,
        },
        placement.origin,
        child,
    )
    .into_any_element()
}

/// Position `child` so its `origin` point sits on viewport-local `at`.
pub fn anchor_at(at: Point, origin: (f64, f64), child: impl IntoElement) -> Div {
    let aligned = |value: f64| {
        assert!(
            value == 0.0 || value == 0.5 || value == 1.0,
            "anchor origins are 0, 0.5 or 1"
        );
        value
    };
    let (ox, oy) = (aligned(origin.0), aligned(origin.1));
    let wrapper = div()
        .absolute()
        .left(px((at.x - ox * ANCHOR_BOX) as f32))
        .top(px((at.y - oy * ANCHOR_BOX) as f32))
        .size(px(ANCHOR_BOX as f32))
        .flex();
    let wrapper = match ox {
        0.0 => wrapper.justify_start(),
        0.5 => wrapper.justify_center(),
        _ => wrapper.justify_end(),
    };
    let wrapper = match oy {
        0.0 => wrapper.items_start(),
        0.5 => wrapper.items_center(),
        _ => wrapper.items_end(),
    };
    wrapper.child(child)
}
