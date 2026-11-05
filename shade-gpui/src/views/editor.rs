//! Editor: the preview canvas (pan / zoom) next to the inspector.

use gpui::{canvas, div, img, prelude::*, px, App, Entity, ObjectFit};
use gpui_component::h_flex;
use shade_canvas::types::Point;

use crate::store::Store;
use crate::theme::Style;
use crate::views::inspector::Inspector;

pub fn render(
    entity: &Entity<Store>,
    state: &Store,
    inspector: Entity<Inspector>,
    cx: &App,
) -> impl IntoElement {
    let style = cx.global::<Style>();
    let preview = state.preview_rect().map(|(preview, rect)| {
        img(preview.image.clone())
            .absolute()
            .left(px(rect.x as f32))
            .top(px(rect.y as f32))
            .w(px(rect.width as f32))
            .h(px(rect.height as f32))
            .object_fit(ObjectFit::Fill)
    });
    let placeholder = state.preview.is_none().then(|| {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(style.text_faint)
            .child("Rendering…")
    });
    let bounds_sink = entity.clone();
    let scroll_target = entity.clone();
    let pinch_target = entity.clone();
    let pick_target = entity.clone();
    h_flex()
        .size_full()
        .child(
            div()
                .id("editor-canvas")
                .relative()
                .flex_1()
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .bg(style.canvas_bg)
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            let scale = window.scale_factor();
                            bounds_sink.update(cx, |s, cx| s.set_viewport_bounds(bounds, scale, cx));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .children(placeholder)
                .children(preview)
                .on_scroll(move |event, window, cx| {
                    let delta = event.delta.pixel_delta(window.line_height());
                    let zoom = event.modifiers.platform || event.modifiers.control;
                    scroll_target.update(cx, |s, cx| {
                        s.scroll(
                            point(event.position),
                            Point {
                                x: f64::from(f32::from(delta.x)),
                                y: f64::from(f32::from(delta.y)),
                            },
                            zoom,
                            cx,
                        )
                    });
                })
                .on_pinch(move |event, _, cx| {
                    pinch_target.update(cx, |s, cx| {
                        s.pinch(point(event.position), f64::from(event.delta), cx)
                    });
                })
                // Inspector white balance eyedropper.
                .when(state.white_balance_picker.is_some(), |d| d.cursor_crosshair())
                .on_mouse_down(gpui::MouseButton::Left, move |event, _, cx| {
                    if pick_target.update(cx, |s, cx| s.pick_white_balance(point(event.position), cx)) {
                        cx.stop_propagation();
                    }
                }),
        )
        .child(inspector)
}

pub fn point(position: gpui::Point<gpui::Pixels>) -> Point {
    Point {
        x: f64::from(f32::from(position.x)),
        y: f64::from(f32::from(position.y)),
    }
}
