//! Photo browser beside the editor (port of `EditorMediaStrip` in
//! `App.tsx`): a floating panel with one column of the active library's
//! displayed pictures; clicking one opens it. Like the grid, rendering a
//! range reports the visible thumbnails to the store.

use std::sync::Arc;

use gpui::{
    div, img, prelude::*, px, uniform_list, Context, Entity, IntoElement, ObjectFit,
    RenderImage, ScrollStrategy, SharedString, Subscription, UniformListScrollHandle,
    Window,
};
use gpui_component::scroll::ScrollableElement;
use gpui_component::v_flex;

use crate::drag_out;
use crate::views::inspector::PANEL_INSET;
use crate::views::media_grid::{edited_dot, rating_overlay, thumbnail_picture};
use shade_gpui::media::{DraggedMedia, Thumbnail};
use shade_gpui::store::Store;
use shade_gpui::theme::{radius, Style, FONT_SIZE_SM};

pub const STRIP_WIDTH: f32 = 112.;
pub const STRIP_PADDING: f32 = 8.;
/// Square thumbnail plus the gap below it.
pub const STRIP_ROW_HEIGHT: f32 = STRIP_WIDTH - STRIP_PADDING * 2. + 6.;

pub struct MediaStrip {
    pub store: Entity<Store>,
    pub scroll: UniformListScrollHandle,
    /// Displayed position of the open picture when last scrolled to.
    pub scrolled_to: Option<usize>,
    /// Thumbnails of the rows the list rendered last; committed to the store
    /// after the frame (see `media_grid::grid_body`).
    pub rendered_thumbnails: Vec<String>,
    pub _subscriptions: Vec<Subscription>,
}

impl MediaStrip {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(&store, |this, _, cx| this.sync(cx))];
        Self {
            store,
            scroll: UniformListScrollHandle::new(),
            scrolled_to: None,
            rendered_thumbnails: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Keep the open picture in view when it changes.
    pub fn sync(&mut self, cx: &mut Context<Self>) {
        let open = open_position(self.store.read(cx));
        if open != self.scrolled_to {
            self.scrolled_to = open;
            if let Some(position) = open {
                self.scroll.scroll_to_item(position, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }
}

/// Position of the open document among the displayed pictures.
pub fn open_position(state: &Store) -> Option<usize> {
    let open = state.open_image_index()?;
    state
        .media
        .displayed
        .iter()
        .position(|index| *index == open)
}

impl Render for MediaStrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let state = self.store.read(cx);
        let count = state.media.displayed.len();
        let body = if count == 0 {
            div()
                .p(px(STRIP_PADDING))
                .text_size(FONT_SIZE_SM)
                .text_color(style.text_faint)
                .child(if state.libraries.is_empty() {
                    "Add a library in the library view."
                } else {
                    "No pictures."
                })
                .into_any_element()
        } else {
            uniform_list(
                "media-strip",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let store = this.store.clone();
                    let state = store.read(cx);
                    let style = *cx.global::<Style>();
                    let open = state.open_image_index();
                    let mut visible = Vec::new();
                    let rows: Vec<_> = range
                        .map(|position| {
                            let index = state.media.displayed[position];
                            let item = &state.images[index];
                            visible.push(item.thumbnail_id());
                            let thumbnail =
                                state.thumbnails.entries.get(&item.thumbnail_id());
                            let target = store.clone();
                            let drag_store = store.clone();
                            let payload_store = store.clone();
                            let drag_image = match thumbnail {
                                Some(Thumbnail::Ready { image, .. }) => {
                                    Some(image.clone())
                                }
                                _ => None,
                            };
                            div().h(px(STRIP_ROW_HEIGHT)).pb(px(6.)).child(
                                div()
                                    .id(SharedString::from(format!("strip-{}", item.key)))
                                    .size_full()
                                    .rounded(radius::SM)
                                    .overflow_hidden()
                                    .border_1()
                                    .cursor_pointer()
                                    .bg(style.surface)
                                    .map(|tile| match open == Some(index) {
                                        true => tile.border_color(style.text_muted),
                                        false => tile
                                            .border_color(gpui::transparent_black())
                                            .hover(|tile| {
                                                tile.border_color(style.border_active)
                                            }),
                                    })
                                    .relative()
                                    .child(thumbnail_picture(thumbnail, &style))
                                    .children(
                                        item.rating.map(|rating| {
                                            rating_overlay(&item.key, rating)
                                        }),
                                    )
                                    .when(item.has_snapshots, |tile| {
                                        tile.child(
                                            edited_dot()
                                                .absolute()
                                                .top(px(6.))
                                                .right(px(6.)),
                                        )
                                    })
                                    .on_drag(
                                        DraggedMedia {
                                            keys: vec![item.key.clone()],
                                        },
                                        move |_, _, _, cx| {
                                            let image = drag_image.clone();
                                            let store = drag_store.clone();
                                            cx.new(|cx| DragThumbnail {
                                                _subscription: cx
                                                    .observe(&store, |_, _, cx| {
                                                        cx.notify()
                                                    }),
                                                store,
                                                image,
                                            })
                                        },
                                    )
                                    .external_drag_payload(
                                        move |dragged: &DraggedMedia, window, cx| {
                                            drag_out::payload(
                                                &payload_store,
                                                &dragged.keys,
                                                window,
                                                cx,
                                            )
                                        },
                                    )
                                    .on_click(move |_, _, cx| {
                                        target.update(cx, |s, cx| s.open_item(index, cx))
                                    }),
                            )
                        })
                        .collect();
                    // As in the grid: only the frame's last render (the visible range) reaches the store.
                    this.rendered_thumbnails = visible;
                    let strip = cx.entity();
                    cx.defer(move |cx| {
                        let visible = strip.read(cx).rendered_thumbnails.clone();
                        store.update(cx, |s, cx| s.set_visible_thumbnails(visible, cx));
                    });
                    rows
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .px(px(STRIP_PADDING))
            .pt(px(STRIP_PADDING))
            .into_any_element()
        };
        div()
            .h_full()
            .flex_shrink_0()
            .p(PANEL_INSET)
            .pr(px(0.))
            .child(
                v_flex()
                    // Floats over the viewport; presses stay with the panel.
                    .occlude()
                    .w(px(STRIP_WIDTH))
                    .h_full()
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(style.panel_border)
                    .bg(style.surface_background)
                    .shadow_lg()
                    .overflow_hidden()
                    .relative()
                    .child(body)
                    .when(count > 0, |panel| panel.vertical_scrollbar(&self.scroll)),
            )
    }
}

/// Drag preview of a strip picture: its thumbnail under the cursor, hidden
/// over the viewport where the picture itself is previewed.
pub struct DragThumbnail {
    pub store: Entity<Store>,
    pub image: Option<Arc<RenderImage>>,
    pub _subscription: Subscription,
}

impl Render for DragThumbnail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.global::<Style>();
        let size = px(STRIP_WIDTH - STRIP_PADDING * 2.);
        if self.store.read(cx).canvas.drop_preview.is_some() {
            return div();
        }
        div()
            .size(size)
            .rounded(radius::SM)
            .overflow_hidden()
            .border_1()
            .border_color(style.border_active)
            .bg(style.panel)
            .shadow_lg()
            .opacity(0.9)
            .children(self.image.clone().map(|image| {
                img(image)
                    .size(size)
                    .aspect_square()
                    .object_fit(ObjectFit::Contain)
            }))
    }
}
