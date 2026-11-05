//! Gradient mask handles (shade-ui Viewport.tsx `drawMaskOverlay`) and the
//! linear / radial switch.

use gpui::{
    hsla, point, prelude::*, px, quad, size, App, BorderStyle, Bounds, Entity, Hsla, PathBuilder,
    Pixels, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, Sizable};
use shade_canvas::types::{Point, WorldTransform};

use super::to_window;
use crate::layer_tools::{GradientShape, LayerTool};
use crate::store::Store;

pub fn paint(state: &Store, transform: WorldTransform, origin: gpui::Point<Pixels>, window: &mut Window) {
    if state.brush_active() {
        return;
    }
    let Some((_, shape)) = state.active_gradient() else {
        return;
    };
    let screen = |p: Point| to_window(transform.world_to_screen(p), origin);
    match shape {
        GradientShape::Linear { .. } => {
            let [(_, start), (_, end)] = shape.handles();
            let (s, e) = (screen(start), screen(end));
            dashed_line(s, e, px(3.), hsla(0., 0., 0., 0.4), window);
            dashed_line(s, e, px(1.5), hsla(0., 0., 1., 0.5), window);
            handle(s, false, window);
            handle(e, true, window);
        }
        GradientShape::Radial { cx, cy, radius } => {
            let c = screen(Point {
                x: f64::from(cx),
                y: f64::from(cy),
            });
            let r = px((f64::from(radius) * transform.scale) as f32);
            ring(c, r, px(3.), hsla(0., 0., 0., 0.3), BorderStyle::Dashed, window);
            ring(c, r, px(1.5), hsla(0., 0., 1., 0.4), BorderStyle::Dashed, window);
            let [(_, edge), _] = shape.handles();
            handle(c, true, window);
            handle(screen(edge), false, window);
        }
    }
}

pub fn dashed_line(
    from: gpui::Point<Pixels>,
    to: gpui::Point<Pixels>,
    width: Pixels,
    color: Hsla,
    window: &mut Window,
) {
    let mut path = PathBuilder::stroke(width).dash_array(&[px(6.), px(4.)]);
    path.move_to(from);
    path.line_to(to);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Circle outline of `radius` around `center`.
pub fn ring(
    center: gpui::Point<Pixels>,
    radius: Pixels,
    width: Pixels,
    color: Hsla,
    border: BorderStyle,
    window: &mut Window,
) {
    let r = radius + width / 2.;
    window.paint_quad(quad(
        Bounds::new(point(center.x - r, center.y - r), size(r * 2., r * 2.)),
        r,
        gpui::transparent_black(),
        width,
        color,
        border,
    ));
}

pub fn disc(center: gpui::Point<Pixels>, radius: Pixels, color: Hsla, window: &mut Window) {
    window.paint_quad(quad(
        Bounds::new(point(center.x - radius, center.y - radius), size(radius * 2., radius * 2.)),
        radius,
        color,
        px(0.),
        gpui::transparent_black(),
        BorderStyle::Solid,
    ));
}

/// Drag handle: dark halo plus a white disc (`filled`) or ring.
pub fn handle(center: gpui::Point<Pixels>, filled: bool, window: &mut Window) {
    ring(center, px(8.5), px(3.), hsla(0., 0., 0., 0.6), BorderStyle::Solid, window);
    if filled {
        disc(center, px(7.), gpui::white(), window);
    } else {
        ring(center, px(7.), px(2.), gpui::white(), BorderStyle::Solid, window);
    }
}

/// "Mask  Linear | Radial" pill while a gradient mask is being edited.
pub fn controls(state: &Store, store: &Entity<Store>, cx: &App) -> Option<impl IntoElement> {
    if state.brush_active() || state.layer_tools.tool == LayerTool::Text {
        return None;
    }
    let (_, shape) = state.active_gradient()?;
    let radial = matches!(shape, GradientShape::Radial { .. });
    let button = |label: &'static str, is_radial: bool| {
        let store = store.clone();
        Button::new(label)
            .xsmall()
            .label(label)
            .map(|b| if radial == is_radial { b.primary() } else { b.ghost() })
            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.set_gradient_kind(is_radial, cx)))
    };
    Some(
        super::brush::pill(cx)
            .child("Mask")
            .child(h_flex().gap_1().child(button("Linear", false)).child(button("Radial", true))),
    )
}
