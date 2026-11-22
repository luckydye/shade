//! Picture grid (port of `PictureGrid.tsx` / `MediaTile.tsx` /
//! `UploadDropOverlay.tsx`): a variable-height virtual list of month headers
//! and tile rows. Rendering a range reports the visible thumbnails to the
//! store, which schedules loads and evicts hidden ones.

use std::rc::Rc;

use gpui::{
    canvas, div, img, prelude::*, px, size, Context, ExternalPaths, MouseButton,
    ObjectFit, SharedString,
};
use gpui_component::rating::Rating;
use gpui_component::scroll::ScrollableElement;
use gpui_component::{v_flex, v_virtual_list, Sizable};
use shade_app::media::MediaGridRow;

use crate::drag_out;
use crate::views::library::{theme_hex, DragBadge, LibraryView, AMBER, BLUE};
use crate::views::media_panels::selection_bar;
use shade_gpui::media::{
    plural, DraggedMedia, Thumbnail, GRID_GAP, GRID_PADDING, MONTH_ROW_HEIGHT,
    TILE_LABEL_HEIGHT, ZOOM_LEVELS,
};
use shade_gpui::store::Store;
use shade_gpui::theme::{radius, spacing, Style, FONT_SIZE_SM};

/// Grid plus the overlays drawn over it (selection bar, upload drop target).
pub fn grid_area(
    view: &LibraryView,
    state: &Store,
    style: &Style,
    cx: &Context<LibraryView>,
) -> impl IntoElement {
    let store = view.store.clone();
    let width_sink = store.clone();
    let min_tile_index = state.tile_size_index;
    let hover_store = store.clone();
    let drop_store = store.clone();
    let uploading = state.media.upload_drag.filter(|_| cx.has_active_drag());
    div()
        .id("grid-area")
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(
            canvas(
                move |bounds, _, cx| {
                    // Deferred: re-flowing the rows mid-frame would desync them from the
                    // virtual list's row sizes, which were computed in this frame's render.
                    let width = f32::from(bounds.size.width) - GRID_PADDING * 2.;
                    let min_tile = ZOOM_LEVELS[min_tile_index];
                    let width_sink = width_sink.clone();
                    cx.defer(move |cx| {
                        width_sink
                            .update(cx, |s, cx| s.set_grid_size(width, min_tile, cx))
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(grid_body(view, state, style, cx))
        .when(!state.media.displayed.is_empty(), |area| {
            area.vertical_scrollbar(&view.scroll)
        })
        .on_drag_move(move |event: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
            let inside = event.bounds.contains(&event.event.position);
            let count = inside.then(|| event.drag(cx).paths().len());
            hover_store.update(cx, |s, cx| s.set_upload_drag(count, cx));
        })
        .on_drop(move |paths: &ExternalPaths, _, cx| {
            let paths = paths.paths().to_vec();
            drop_store.update(cx, |s, cx| s.upload_paths(paths, None, cx));
        })
        .children(uploading.map(|count| upload_overlay(count, state, style)))
        .children(
            (!state.media.selection.selected.is_empty())
                .then(|| selection_bar(&store, state, style)),
        )
}

pub fn upload_overlay(count: usize, state: &Store, style: &Style) -> impl IntoElement {
    let label = if count == 1 {
        "Drop 1 File To Upload".to_owned()
    } else {
        format!("Drop {count} Files To Upload")
    };
    div()
        .absolute()
        .inset(spacing::XS3)
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::LG)
        .border_1()
        .border_dashed()
        .border_color(style.border_active)
        .bg(style.surface_active.opacity(0.68))
        .child(
            v_flex()
                .items_center()
                .gap(spacing::XS4)
                .px(spacing::XS)
                .py(spacing::XS2)
                .rounded(radius::XL)
                .border_1()
                .border_color(style.border_active)
                .bg(style.surface_header)
                .child(div().text_color(style.text).child(label))
                .child(
                    div().text_color(style.text_faint).child(
                        state
                            .active_library_entry()
                            .map_or("Selected library".into(), |l| l.name.clone()),
                    ),
                ),
        )
}

pub fn grid_body(
    view: &LibraryView,
    state: &Store,
    style: &Style,
    cx: &Context<LibraryView>,
) -> gpui::AnyElement {
    if state.media.displayed.is_empty() {
        return empty_state(state, style).into_any_element();
    }
    let sizes: Rc<Vec<_>> = Rc::new(
        (0..state.media.rows.len())
            .map(|row| {
                size(
                    px(0.),
                    px(state.row_height(row)
                        + if row + 1 < state.media.rows.len() {
                            GRID_GAP
                        } else {
                            0.
                        }),
                )
            })
            .collect(),
    );
    v_virtual_list(cx.entity(), "media-grid", sizes, |this, range, _, cx| {
        let store = this.store.clone();
        let state = store.read(cx);
        let style = *cx.global::<Style>();
        let open = state.open_image_index();
        let mut visible = Vec::new();
        let rows: Vec<_> = range
            .map(|row| match &state.media.rows[row] {
                MediaGridRow::Month(_) => div()
                    .h(px(MONTH_ROW_HEIGHT + GRID_GAP))
                    .px(px(GRID_PADDING + 2.))
                    .flex()
                    .items_center()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(style.text_muted)
                    .child(state.media.row_labels[&row].clone())
                    .into_any_element(),
                MediaGridRow::Items(items) => div()
                    .flex()
                    .gap(px(GRID_GAP))
                    .px(px(GRID_PADDING))
                    .pb(px(GRID_GAP))
                    .children(items.clone().map(|position| {
                        let item = &state.images[state.media.displayed[position]];
                        visible.push(item.thumbnail_id());
                        tile(&store, state, position, open, &style)
                    }))
                    .into_any_element(),
            })
            .collect();
        // The list also renders a single row to measure it; only the last render
        // of a frame (the visible range) may reach the store, else loads of the
        // other rows would be aborted and restarted every frame.
        this.rendered_thumbnails = visible;
        let view = cx.entity();
        cx.defer(move |cx| {
            let visible = view.read(cx).rendered_thumbnails.clone();
            store.update(cx, |s, cx| s.set_visible_thumbnails(visible, cx));
        });
        rows
    })
    .track_scroll(&view.scroll)
    .into_any_element()
}

/// `open` is the index of the open document in `state.images`.
pub fn tile(
    store: &gpui::Entity<Store>,
    state: &Store,
    position: usize,
    open: Option<usize>,
    style: &Style,
) -> impl IntoElement {
    let item = &state.images[state.media.displayed[position]];
    let selection = &state.media.selection;
    let selected = selection.contains(&item.key);
    let active = open == Some(state.media.displayed[position]);
    let focused = selection.focused.as_ref() == Some(&item.key);
    let highlighted = selected || active;
    let width = state.tile_width();
    let thumbnail = state.thumbnails.entries.get(&item.thumbnail_id());
    let failed = match thumbnail {
        Some(Thumbnail::Failed(error)) => Some(error.clone()),
        _ => None,
    };
    let picture = thumbnail_picture(thumbnail, style);
    let dragged = if selected {
        selection.selected.clone()
    } else {
        vec![item.key.clone()]
    };
    let key = item.key.clone();
    let toggle_key = item.key.clone();
    let right_click_key = item.key.clone();
    let click_store = store.clone();
    let right_click_store = store.clone();
    let toggle_store = store.clone();
    let drag_store = store.clone();
    let payload_store = store.clone();
    let show_check = !selection.selected.is_empty();
    div()
        .id(SharedString::from(item.key.clone()))
        .relative()
        .w(px(width))
        .h(px(width + TILE_LABEL_HEIGHT))
        .flex()
        .flex_col()
        .rounded(radius::SM)
        .border_1()
        .cursor_pointer()
        .map(|tile| {
            if highlighted {
                tile.border_color(style.border_active)
                    .bg(style.surface_active)
            } else if failed.is_some() {
                tile.border_color(theme_hex(0xef4444).opacity(0.5))
                    .bg(style.surface_subtle)
            } else {
                tile.border_color(gpui::transparent_black())
                    .hover(|tile| tile.border_color(style.border).bg(style.surface_hover))
            }
        })
        .when(focused, |tile| {
            tile.border_2().border_color(style.text_muted)
        })
        .child(
            div()
                .relative()
                .w_full()
                .h(px(width - 2.))
                .rounded(radius::MD)
                .overflow_hidden()
                .bg(style.surface)
                .child(picture)
                .children(item.rating.map(|rating| rating_overlay(&item.key, rating))),
        )
        .child(
            div()
                .w_full()
                .flex_1()
                .flex()
                .items_center()
                .gap(spacing::XS5)
                .px(spacing::XS5)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(FONT_SIZE_SM)
                        .text_color(if highlighted {
                            style.text
                        } else {
                            style.text_faint
                        })
                        .child(item.name.clone()),
                )
                .when(item.has_snapshots, |row| row.child(edited_dot())),
        )
        .when(show_check, |tile| {
            tile.child(
                div()
                    .id("check")
                    .absolute()
                    .left(px(10.))
                    .top(px(10.))
                    .size(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::XS4)
                    .border_1()
                    .text_xs()
                    .map(|check| {
                        if selected {
                            check
                                .border_color(style.border_active)
                                .bg(style.surface_solid_active)
                                .text_color(style.text)
                                .child("✓")
                        } else {
                            check
                                .border_color(gpui::white().opacity(0.45))
                                .bg(gpui::black().opacity(0.35))
                        }
                    })
                    .on_click(move |event, _, cx| {
                        cx.stop_propagation();
                        let shift = event.modifiers().shift;
                        toggle_store.update(cx, |s, cx| {
                            s.toggle_selection(&toggle_key, shift, cx)
                        });
                    }),
            )
        })
        .on_click(move |event, _, cx| {
            let modifiers = event.modifiers();
            click_store.update(cx, |s, cx| s.click_item(&key, modifiers, cx));
        })
        .on_mouse_down(MouseButton::Right, move |_, _, cx| {
            right_click_store.update(cx, |s, cx| s.right_click_item(&right_click_key, cx));
        })
        .on_drag(DraggedMedia { keys: dragged }, move |dragged, _, _, cx| {
            drag_store.update(cx, |s, cx| s.set_upload_drag(None, cx));
            let count = dragged.keys.len();
            let label = format!("image{}", plural(count)).into();
            cx.new(|_| DragBadge {
                label,
                count: Some(count),
            })
        })
        .external_drag_payload(move |dragged: &DraggedMedia, window, cx| {
            drag_out::payload(&payload_store, &dragged.keys, window, cx)
        })
}

/// The thumbnail of a tile: the image (contained in a square), its load
/// error, or a placeholder while loading.
pub fn thumbnail_picture(
    thumbnail: Option<&Thumbnail>,
    style: &Style,
) -> gpui::AnyElement {
    match thumbnail {
        Some(Thumbnail::Ready { image, .. }) => {
            // `img` lays itself out at the image's aspect ratio unless one is set, which
            // makes portrait images taller than the tile and crops them.
            img(image.clone())
                .size_full()
                .aspect_square()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        }
        Some(Thumbnail::Failed(error)) => v_flex()
            .size_full()
            .justify_end()
            .items_center()
            .p(spacing::XS4)
            .bg(gpui::black().opacity(0.8))
            .child(
                div()
                    .text_color(theme_hex(0xf87171))
                    .child("Thumbnail failed"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme_hex(0xfecaca))
                    .line_clamp(3)
                    .child(error.clone()),
            )
            .into_any_element(),
        None => div().size_full().bg(style.surface_hover).into_any_element(),
    }
}

/// Empty grid: offline, still scanning, or nothing (matching).
pub fn empty_state(state: &Store, style: &Style) -> impl IntoElement {
    let library = state.active_library_entry();
    let (title, body) = if library.is_some_and(|l| l.is_offline()) && state.images.is_empty() {
        (
            "This library is currently offline".to_owned(),
            "Nothing from it has been synced yet. Reconnect it to browse its images.".to_owned(),
        )
    } else if state.media.listing.is_some() || !state.media.listing_complete {
        // A scan lists the whole bucket / tree before items arrive; its total grows meanwhile.
        let found = state
            .media
            .scan
            .as_ref()
            .map_or(state.images.len() as u64, |scan| scan.total);
        (
            if found > 0 {
                format!("Found {found} images...")
            } else {
                "Scanning library...".into()
            },
            if state.media.listing.is_some() {
                "Loading your library.".into()
            } else {
                "Indexing images in this library. This may take a while for large or remote libraries.".into()
            },
        )
    } else if !state.media.filters.is_empty() {
        (
            format!("No media match \"{}\".", state.media.filters.join(", ")),
            String::new(),
        )
    } else {
        (
            format!(
                "No images found in {}.",
                library.map_or("this library", |l| l.name.as_str())
            ),
            String::new(),
        )
    };
    v_flex()
        .size_full()
        .items_center()
        .pt(spacing::M)
        .gap(spacing::XS4)
        .child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(style.text)
                .child(title),
        )
        .child(
            div()
                .max_w(px(384.))
                .text_color(style.text_faint)
                .child(body),
        )
}

/// Read-only stars over the bottom of a picture's thumbnail.
pub fn rating_overlay(key: &str, rating: u8) -> impl IntoElement {
    div()
        .absolute()
        .bottom(px(6.))
        .w_full()
        .flex()
        .justify_center()
        .child(
            Rating::new(SharedString::from(format!("rating-{key}")))
                .value(usize::from(rating))
                .xsmall()
                .color(theme_hex(AMBER))
                .disabled(true),
        )
}

/// Marks a picture that has saved edits (snapshots).
pub fn edited_dot() -> gpui::Div {
    div()
        .size(px(8.))
        .rounded_full()
        .bg(theme_hex(BLUE).opacity(0.9))
}
