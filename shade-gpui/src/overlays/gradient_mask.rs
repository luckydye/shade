//! Gradient mask handles (shade-web Viewport.tsx `drawMaskOverlay`) and the
//! linear / radial switch, while the selected layer's gradient mask is
//! selected.

use gpui::{
    hsla, prelude::*, AnyElement, App, BorderStyle, Context, CursorStyle, Entity, Window,
};
use shade_canvas::types::Point;

use super::{disc, ring, stroke, Overlay, OverlayView, Pointer};
use crate::canvas::Tool;
use crate::layer_tools::{GradientDrag, GradientShape};
use crate::store::Store;
use crate::theme::Style;
use crate::views::layer_controls::{pill, segment, segments, settings_row};

pub struct GradientMaskOverlay;

/// The gradient being edited, unless brush painting or text editing owns
/// the canvas.
pub fn shown(store: &Store) -> Option<(usize, GradientShape)> {
    if store.brush_active() || store.canvas.tool == Tool::Text {
        return None;
    }
    store.active_gradient()
}

/// Drag handle: dark halo plus a white disc (`filled`) or ring.
pub fn grip(view: &OverlayView, center: Point, filled: bool, window: &mut Window) {
    ring(
        view,
        center,
        8.5,
        3.0,
        hsla(0., 0., 0., 0.6),
        BorderStyle::Solid,
        window,
    );
    match filled {
        true => disc(view, center, 7.0, gpui::white(), window),
        false => ring(
            view,
            center,
            7.0,
            2.0,
            gpui::white(),
            BorderStyle::Solid,
            window,
        ),
    }
}

impl Overlay for GradientMaskOverlay {
    fn pointer_down(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        _: &mut Context<Store>,
    ) -> bool {
        if shown(store).is_none() {
            return false;
        }
        let Some(handle) = store.gradient_handle_at(view, pointer.position) else {
            return false;
        };
        let (layer_idx, origin) = store
            .active_gradient()
            .expect("a handle implies a gradient");
        store.layer_tools.gradient_drag = Some(GradientDrag {
            layer_idx,
            handle,
            start: pointer.position,
            origin,
        });
        true
    }

    fn pointer_move(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) {
        store.drag_gradient(view, pointer.position, cx);
    }

    fn pointer_up(
        &self,
        store: &mut Store,
        _: &OverlayView,
        _: &Pointer,
        cx: &mut Context<Store>,
    ) {
        store.end_gradient_drag(cx);
    }

    fn cursor(
        &self,
        store: &Store,
        view: &OverlayView,
        position: Point,
    ) -> Option<CursorStyle> {
        shown(store)?;
        store
            .gradient_handle_at(view, position)
            .map(|_| CursorStyle::PointingHand)
    }

    fn paint(&self, store: &Store, view: &OverlayView, window: &mut Window, _: &App) {
        let Some((_, shape)) = shown(store) else {
            return;
        };
        match shape {
            GradientShape::Linear { .. } => {
                let [(_, start), (_, end)] =
                    shape.handles().map(|(h, p)| (h, view.to_screen(p)));
                stroke(
                    view,
                    &[start, end],
                    false,
                    3.0,
                    Some(5.0),
                    hsla(0., 0., 0., 0.4),
                    window,
                );
                stroke(
                    view,
                    &[start, end],
                    false,
                    1.5,
                    Some(5.0),
                    hsla(0., 0., 1., 0.5),
                    window,
                );
                grip(view, start, false, window);
                grip(view, end, true, window);
            }
            GradientShape::Radial { cx, cy, radius } => {
                let center = view.to_screen(Point {
                    x: f64::from(cx),
                    y: f64::from(cy),
                });
                let r = f64::from(radius) * view.transform.scale;
                ring(
                    view,
                    center,
                    r,
                    3.0,
                    hsla(0., 0., 0., 0.3),
                    BorderStyle::Dashed,
                    window,
                );
                ring(
                    view,
                    center,
                    r,
                    1.5,
                    hsla(0., 0., 1., 0.4),
                    BorderStyle::Dashed,
                    window,
                );
                let [(_, edge), _] = shape.handles();
                grip(view, center, true, window);
                grip(view, view.to_screen(edge), false, window);
            }
        }
    }

    /// "Linear | Radial" pill above the tool bar.
    fn elements(
        &self,
        store: &Store,
        _: &OverlayView,
        entity: &Entity<Store>,
        cx: &App,
    ) -> Vec<AnyElement> {
        let Some((_, shape)) = shown(store) else {
            return Vec::new();
        };
        let radial = matches!(shape, GradientShape::Radial { .. });
        let style = *cx.global::<Style>();
        let button = |id: &'static str, label: &'static str, is_radial: bool| {
            let store = entity.clone();
            segment(id, label, radial == is_radial, &style).on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.set_gradient_kind(is_radial, cx))
            })
        };
        vec![settings_row()
            .child(
                pill(cx).child(
                    segments(&style)
                        .child(button("gradient-linear", "Linear", false))
                        .child(button("gradient-radial", "Radial", true)),
                ),
            )
            .into_any_element()]
    }
}
