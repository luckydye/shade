//! Library: media-library list plus the image grid of the active library.
//! The grid is a `uniform_list` of rows, each holding `columns` tiles, so only
//! visible thumbnails are laid out, painted and requested.

use gpui::{div, img, prelude::*, px, uniform_list, App, Entity, Pixels, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{v_flex, ActiveTheme, Sizable};

use crate::actions::Open;
use crate::store::{Store, Thumbnail};
use crate::theme::{radius, spacing, Style};

pub const GRID_PADDING: Pixels = spacing::XS2;
pub const GRID_GAP: Pixels = spacing::XS3;
pub const LABEL_HEIGHT: Pixels = px(24.);
pub const SIDEBAR_WIDTH: Pixels = px(200.);

pub fn render(entity: &Entity<Store>, state: &Store, window: &Window, cx: &App) -> impl IntoElement {
    let style = cx.global::<Style>();
    let sidebar = v_flex()
        .w(SIDEBAR_WIDTH)
        .h_full()
        .flex_shrink_0()
        .p(spacing::XS3)
        .gap(spacing::XS5)
        .bg(cx.theme().sidebar)
        .border_r_1()
        .border_color(style.border)
        .children(state.libraries.iter().enumerate().map(|(i, library)| {
            let active = state.active_library.as_ref() == Some(&library.id);
            let id = library.id.clone();
            let entity = entity.clone();
            Button::new(("library", i))
                .small()
                .when(active, |b| b.primary())
                .when(!active, |b| b.ghost())
                .label(library.name.clone())
                .on_click(move |_, _, cx| entity.update(cx, |s, cx| s.select_library(id.clone(), cx)))
        }));
    div()
        .size_full()
        .flex()
        .child(sidebar)
        .child(div().flex_1().min_w_0().h_full().child(grid(entity, state, window, cx)))
}

pub fn grid(entity: &Entity<Store>, state: &Store, window: &Window, cx: &App) -> gpui::AnyElement {
    if state.images.is_empty() {
        return v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap(spacing::XS3)
            .child(
                div()
                    .text_color(cx.global::<Style>().text_muted)
                    .child("No images in this library."),
            )
            .child(
                Button::new("open-empty")
                    .primary()
                    .small()
                    .label("Open…")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Open), cx)),
            )
            .into_any_element();
    }

    let tile = px(state.tile_size());
    let available = window.viewport_size().width - SIDEBAR_WIDTH - GRID_PADDING * 2.;
    let columns = (((available + GRID_GAP) / (tile + GRID_GAP)).floor() as usize).max(1);
    let rows = state.images.len().div_ceil(columns);
    let entity = entity.clone();

    uniform_list("library-grid", rows, move |range, _, cx| {
        let state = entity.read(cx);
        let style = *cx.global::<Style>();
        let accent = cx.theme().primary;
        let open = state.open_image_index();
        let mut missing = Vec::new();
        let rows = range
            .map(|row| {
                let start = row * columns;
                let end = (start + columns).min(state.images.len());
                div()
                    .flex()
                    .gap(GRID_GAP)
                    .px(GRID_PADDING)
                    .pb(GRID_GAP)
                    .children((start..end).map(|i| {
                        let image = &state.images[i];
                        let thumbnail = match state.thumbnails.get(&image.path) {
                            Some(Thumbnail::Ready(thumb)) => {
                                Some(img(thumb.clone()).max_w_full().max_h_full())
                            }
                            Some(Thumbnail::Loading | Thumbnail::Failed) => None,
                            None => {
                                missing.push(image.path.clone());
                                None
                            }
                        };
                        let path = image.path.clone();
                        let entity = entity.clone();
                        v_flex()
                            .id(("tile", i))
                            .w(tile)
                            .h(tile + LABEL_HEIGHT)
                            .rounded(radius::MD)
                            .overflow_hidden()
                            .border_2()
                            .border_color(if open == Some(i) { accent } else { style.border })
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
                                    .children(thumbnail),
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
                                    .child(image.name.clone()),
                            )
                            .on_click(move |_, _, cx| {
                                entity.update(cx, |s, cx| s.open_path(path.clone(), cx))
                            })
                    }))
            })
            .collect();
        if !missing.is_empty() {
            entity.update(cx, |s, cx| s.request_thumbnails(missing, cx));
        }
        rows
    })
    .pt(GRID_PADDING)
    .size_full()
    .into_any_element()
}
