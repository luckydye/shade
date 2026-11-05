//! Library grid. Virtualized as a `uniform_list` of rows, each row holding
//! `columns` tiles, so only visible thumbnails are laid out and painted.

use gpui::{div, img, prelude::*, px, uniform_list, App, Entity, Pixels, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{v_flex, ActiveTheme, Sizable};

use crate::actions::Open;
use crate::state::AppState;
use crate::theme::{radius, spacing, Style};

pub const GRID_PADDING: Pixels = spacing::XS2;
pub const GRID_GAP: Pixels = spacing::XS3;
pub const LABEL_HEIGHT: Pixels = px(24.);

pub fn render(
    entity: &Entity<AppState>,
    state: &AppState,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    if state.photos.is_empty() {
        return v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap(spacing::XS3)
            .child(
                div()
                    .text_color(cx.global::<Style>().text_muted)
                    .child(if state.loading { "Loading…" } else { "No images loaded." }),
            )
            .child(
                Button::new("open-empty")
                    .primary()
                    .small()
                    .label("Open Images…")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Open), cx)),
            )
            .into_any_element();
    }

    let tile = px(state.tile_size());
    let available = window.viewport_size().width - GRID_PADDING * 2.;
    let columns = (((available + GRID_GAP) / (tile + GRID_GAP)).floor() as usize).max(1);
    let rows = state.photos.len().div_ceil(columns);
    let entity = entity.clone();

    uniform_list("library-grid", rows, move |range, _, cx| {
        let state = entity.read(cx);
        let style = *cx.global::<Style>();
        let accent = cx.theme().primary;
        range
            .map(|row| {
                let start = row * columns;
                let end = (start + columns).min(state.photos.len());
                div()
                    .flex()
                    .gap(GRID_GAP)
                    .px(GRID_PADDING)
                    .pb(GRID_GAP)
                    .children((start..end).map(|i| {
                        let photo = &state.photos[i];
                        let selected = state.selected == Some(i);
                        let entity = entity.clone();
                        v_flex()
                            .id(("tile", i))
                            .w(tile)
                            .h(tile + LABEL_HEIGHT)
                            .rounded(radius::MD)
                            .overflow_hidden()
                            .border_2()
                            .border_color(if selected { accent } else { style.border })
                            .hover(|s| s.border_color(style.border_active))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .bg(style.canvas_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(img(photo.thumb.clone()).max_w_full().max_h_full()),
                            )
                            .child(
                                div()
                                    .h(LABEL_HEIGHT)
                                    .px(spacing::XS4)
                                    .flex()
                                    .items_center()
                                    .bg(style.surface_header)
                                    .text_color(style.text_muted)
                                    .truncate()
                                    .child(photo.name.clone()),
                            )
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |s, cx| s.open_editor(i, cx))
                            })
                    }))
            })
            .collect()
    })
    .pt(GRID_PADDING)
    .size_full()
    .into_any_element()
}
