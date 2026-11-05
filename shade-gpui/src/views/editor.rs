use gpui::{div, img, prelude::*, App, Entity, ObjectFit};
use gpui_component::h_flex;

use crate::state::AppState;
use crate::theme::Style;
use crate::views::inspector::Inspector;

pub fn render(state: &AppState, inspector: Entity<Inspector>, cx: &App) -> impl IntoElement {
    let style = cx.global::<Style>();
    let preview = match &state.rendered {
        Some(image) => img(image.clone())
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(style.text_faint)
            .child("Rendering…")
            .into_any_element(),
    };
    h_flex()
        .size_full()
        .child(
            div()
                .flex_1()
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .bg(style.canvas_bg)
                .child(preview),
        )
        .child(inspector)
}
