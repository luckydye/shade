//! Collection sidebar (`CollectionSidebar.tsx`) and the batch-action
//! selection bar (`SelectionBar.tsx`).

use gpui::{div, prelude::*, px, AnyElement, Context, Entity, FontWeight, SharedString};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_component::rating::Rating;
use gpui_component::scroll::ScrollableElement;
use gpui_component::{h_flex, v_flex, Disableable, IconName, Sizable};

use crate::views::library::{
    act, library_select, theme_hex, DragBadge, LibraryView, AMBER,
};
use shade_gpui::media::{rating_collection_id, DraggedCollection, DraggedMedia};
use shade_gpui::store::Store;
use shade_gpui::theme::{
    radius, spacing, Style, CONTROL_HEIGHT, FONT_SIZE_SM, FONT_SIZE_XS,
};

pub const COLLECTION_SIDEBAR_WIDTH: f32 = 240.;
/// Height of the sidebar header and the grid bar, so their borders line up.
pub const LIBRARY_HEADER_HEIGHT: gpui::Pixels = px(60.);

pub fn format_count(count: usize) -> String {
    if count >= 1000 {
        format!("{:.1}k", count as f64 / 1000.)
    } else {
        count.to_string()
    }
}

pub fn sidebar_item(
    id: impl Into<gpui::ElementId>,
    active: bool,
    style: &Style,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(spacing::XS4)
        .h(CONTROL_HEIGHT)
        .flex_shrink_0()
        .px(spacing::XS3)
        .rounded(radius::MD)
        .cursor_pointer()
        .map(|item| {
            if active {
                item.bg(style.surface_active).text_color(style.text)
            } else {
                item.text_color(style.text_muted)
                    .hover(|item| item.bg(style.surface_hover).text_color(style.text))
            }
        })
}

/// The automatic rating filters that have images: 5 to 1 stars, then unrated.
fn rating_collections(
    store: &Entity<Store>,
    state: &Store,
    style: &Style,
    counts: &[usize; 6],
) -> Vec<AnyElement> {
    [5u8, 4, 3, 2, 1, 0]
        .into_iter()
        .filter(|rating| counts[*rating as usize] > 0)
        .map(|rating| {
            let id = rating_collection_id(rating);
            let selected = state.media.selected_collection.as_deref() == Some(id.as_str());
            let label = if rating == 0 {
                div().child("Unrated").into_any_element()
            } else {
                Rating::new(SharedString::from(format!(
                    "rating-filter-{rating}"
                )))
                .value(rating as usize)
                .small()
                .disabled(true)
                .color(gpui::white())
                .into_any_element()
            };
            let click_store = store.clone();
            sidebar_item(
                SharedString::from(format!("rating-collection-{rating}")),
                selected,
                style,
            )
            .child(label)
            .child(count_label(counts[rating as usize], style))
            .on_click(move |_, _, cx| {
                click_store.update(cx, |s, cx| {
                    s.select_collection(Some(id.clone()), cx)
                })
            })
            .into_any_element()
        })
        .collect()
}

pub fn collection_sidebar(
    view: &LibraryView,
    state: &Store,
    style: &Style,
    cx: &Context<LibraryView>,
) -> impl IntoElement {
    let style = *style;
    let store = &view.store;
    let selected = state.media.selected_collection.as_ref();
    let rating_counts = state.rating_counts();
    let collections =
        state
            .media
            .collections
            .iter()
            .enumerate()
            .map(|(index, collection)| {
                if let Some((_, input, _)) = view
                    .rename
                    .as_ref()
                    .filter(|(id, _, _)| id == &collection.id)
                {
                    return div()
                        .h(CONTROL_HEIGHT)
                        .flex()
                        .items_center()
                        .child(Input::new(input))
                        .into_any_element();
                }
                let id = collection.id.clone();
                let name: SharedString = collection.name.clone().into();
                let (rename_id, rename_name) = (id.clone(), collection.name.clone());
                let (menu_store, menu_id, menu_name) =
                    (store.clone(), id.clone(), collection.name.clone());
                let view_entity = cx.entity();
                let (drop_store, drop_id) = (store.clone(), id.clone());
                let reorder_store = store.clone();
                sidebar_item(
                    SharedString::from(format!("collection-{}", collection.id)),
                    selected == Some(&collection.id),
                    &style,
                )
                .child(div().min_w_0().truncate().child(name.clone()))
                .child(count_label(collection.item_count as usize, &style))
                .on_click(cx.listener(
                    move |this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.start_rename(
                                rename_id.clone(),
                                rename_name.clone(),
                                window,
                                cx,
                            );
                            return;
                        }
                        let id = id.clone();
                        this.store
                            .update(cx, |s, cx| s.select_collection(Some(id), cx));
                    },
                ))
                .drag_over::<DraggedMedia>(move |item, _, _, _| {
                    item.bg(style.surface_active)
                        .border_1()
                        .border_color(style.border_active)
                })
                .on_drop(move |dragged: &DraggedMedia, _, cx| {
                    let (id, keys) = (drop_id.clone(), dragged.keys.clone());
                    drop_store.update(cx, |s, cx| s.add_to_collection(id, keys, cx));
                })
                .on_drag(
                    DraggedCollection {
                        id: collection.id.clone(),
                        name: name.clone(),
                    },
                    |dragged, _, _, cx| {
                        cx.new(|_| DragBadge {
                            label: dragged.name.clone(),
                            count: None,
                        })
                    },
                )
                .drag_over::<DraggedCollection>(move |item, _, _, _| {
                    item.border_t_2().border_color(style.border_active)
                })
                .on_drop(move |dragged: &DraggedCollection, _, cx| {
                    let id = dragged.id.clone();
                    reorder_store.update(cx, |s, cx| s.move_collection(id, index, cx));
                })
                .context_menu(move |menu, _, _| {
                    let (rename_id, rename_name) = (menu_id.clone(), menu_name.clone());
                    let view_entity = view_entity.clone();
                    let delete_id = menu_id.clone();
                    menu.item(PopupMenuItem::new("Rename").on_click(
                        move |_, window, cx| {
                            let (id, name) = (rename_id.clone(), rename_name.clone());
                            view_entity.update(cx, |view, cx| {
                                view.start_rename(id, name, window, cx)
                            });
                        },
                    ))
                    .item(
                        PopupMenuItem::new("Delete")
                            .on_click(act(&menu_store, move |s, cx| {
                                s.delete_collection(delete_id.clone(), cx)
                            })),
                    )
                })
                .into_any_element()
            });
    v_flex()
        .w(px(COLLECTION_SIDEBAR_WIDTH))
        .h_full()
        .flex_shrink_0()
        .border_r_1()
        .border_color(style.border)
        .child(
            h_flex()
                .h(LIBRARY_HEADER_HEIGHT)
                .flex_shrink_0()
                .px(spacing::XS3)
                .gap(spacing::XS5)
                .border_b_1()
                .border_color(style.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(library_select(store, state, &style)),
                ),
        )
        .when(state.active_library.is_some(), |sidebar| {
            sidebar.child(
                v_flex()
                    .id("collections")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(spacing::XS3)
                    .py(spacing::XS4)
                    .gap(px(2.))
                    .child(
                        sidebar_item("all-photos", selected.is_none(), &style)
                            .child(div().min_w_0().truncate().child("All Photos"))
                            .child(count_label(state.images.len(), &style))
                            .on_click(act(store, |s, cx| s.select_collection(None, cx))),
                    )
                    .when(rating_counts.iter().any(|count| *count > 0), |list| {
                        list.child(
                            h_flex()
                                .mt(spacing::XS3)
                                .pl(spacing::XS3)
                                .text_size(FONT_SIZE_XS)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(style.text_faint)
                                .child("RATINGS"),
                        )
                        .children(rating_collections(
                            store,
                            state,
                            &style,
                            &rating_counts,
                        ))
                    })
                    .child(
                        h_flex()
                            .mt(spacing::XS3)
                            .pl(spacing::XS3)
                            .justify_between()
                            .text_size(FONT_SIZE_XS)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(style.text_faint)
                            .child("COLLECTIONS")
                            .child(
                                Button::new("new-collection")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Plus)
                                    .tooltip("New Collection")
                                    .on_click(act(store, |s, cx| {
                                        s.create_collection(Vec::new(), cx)
                                    })),
                            ),
                    )
                    .children(collections),
            )
        })
}

pub fn count_label(count: usize, style: &Style) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .text_size(FONT_SIZE_SM)
        .text_color(style.text_faint)
        .child(format_count(count))
}

pub fn bar_button(id: &'static str, label: &'static str, style: &Style) -> Button {
    Button::new(id)
        .secondary()
        .small()
        .label(label)
        .h(px(28.))
        .px(spacing::XS3)
        .text_color(style.text_muted)
}

pub fn selection_bar(
    store: &Entity<Store>,
    state: &Store,
    style: &Style,
) -> impl IntoElement {
    let busy = state.media.busy;
    let count = state.media.selection.selected.len();
    let presets_store = store.clone();
    let collections: Vec<(String, String)> = state
        .media
        .collections
        .iter()
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect();
    let collection_store = store.clone();
    let copy_targets: Vec<(String, String)> = state
        .libraries
        .iter()
        .filter(|l| l.is_writable() && Some(&l.id) != state.active_library.as_ref())
        .map(|l| (l.id.clone(), l.name.clone()))
        .collect();
    let copy_store = store.clone();
    let rating_store = store.clone();
    let rateable = state
        .selected_items()
        .iter()
        .any(|item| item.collection_fingerprint().is_some());
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(spacing::XS4)
        .px(spacing::XS4)
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .gap(spacing::XS4)
                .px(spacing::XS3)
                .py(px(6.))
                .rounded(radius::LG)
                .border_1()
                .border_color(style.panel_border)
                .bg(style.surface_header)
                .shadow_lg()
                .child(
                    h_flex()
                        .items_center()
                        .gap(spacing::XS3)
                        .pl(spacing::XS5)
                        .child(div().text_color(style.text_faint).child(format!("{count} selected")))
                        .when(rateable, |row| {
                            row.child(
                                Rating::new("selection-rating")
                                    .value(usize::from(state.selection_rating().unwrap_or(0)))
                                    .xsmall()
                                    .color(theme_hex(AMBER))
                                    .on_click(move |value, _, cx| {
                                        let rating = u8::try_from(*value).expect("rating fits in u8");
                                        rating_store.update(cx, |s, cx| {
                                            s.set_selection_rating((rating > 0).then_some(rating), cx)
                                        });
                                    }),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .gap(spacing::XS4)
                        .child(
                            bar_button("open-selected", "Open Selected", style)
                                .on_click(act(store, |s, cx| s.open_selected(cx))),
                        )
                        .child(
                            bar_button("export-selected", "Export Selected", style)
                                .disabled(busy)
                                .on_click(act(store, |s, cx| s.export_selected(cx))),
                        )
                        .child(bar_button("apply-preset", "Apply Preset", style).disabled(busy).dropdown_menu_with_anchor(gpui::Anchor::BottomRight, move |mut menu, _, cx| {
                            let presets = presets_store.read(cx).core.app.list_presets();
                            match presets {
                                Ok(presets) if presets.is_empty() => menu = menu.label("No presets saved"),
                                Ok(presets) => {
                                    for preset in presets {
                                        let name = preset.name.clone();
                                        menu = menu.item(PopupMenuItem::new(preset.name).on_click(act(&presets_store, move |s, cx| {
                                            s.apply_preset_to_selected(name.clone(), cx)
                                        })));
                                    }
                                }
                                Err(error) => menu = menu.label(error.to_string()),
                            }
                            menu.separator().item(
                                PopupMenuItem::new("Clear Edits").on_click(act(&presets_store, |s, cx| s.clear_edits_of_selected(cx))),
                            )
                        }))
                        .child(bar_button("add-to-collection", "Add to Collection", style).dropdown_menu_with_anchor(gpui::Anchor::BottomRight, move |mut menu, _, _| {
                            for (id, name) in &collections {
                                let id = id.clone();
                                menu = menu.item(PopupMenuItem::new(name.clone()).on_click(act(&collection_store, move |s, cx| {
                                    let keys = s.media.selection.selected.clone();
                                    s.add_to_collection(id.clone(), keys, cx)
                                })));
                            }
                            menu.separator().item(PopupMenuItem::new("+ New Collection").on_click(act(&collection_store, |s, cx| {
                                let keys = s.media.selection.selected.clone();
                                s.create_collection(keys, cx)
                            })))
                        }))
                        .when(!copy_targets.is_empty(), |bar| {
                            bar.child(bar_button("copy-to-library", "Copy to Library", style).disabled(busy).dropdown_menu_with_anchor(gpui::Anchor::BottomRight, move |mut menu, _, _| {
                                for (id, name) in &copy_targets {
                                    let id = id.clone();
                                    menu = menu.item(PopupMenuItem::new(name.clone()).on_click(act(&copy_store, move |s, cx| {
                                        let keys = s.media.selection.selected.clone();
                                        s.copy_to_library(id.clone(), keys, cx)
                                    })));
                                }
                                menu
                            }))
                        })
                        .when(state.user_collection_selected(), |bar| {
                            bar.child(
                                bar_button("remove-from-collection", "Remove from Collection", style)
                                    .danger()
                                    .outline()
                                    .text_color(style.text_danger)
                                    .on_click(act(store, |s, cx| s.remove_selected_from_collection(cx))),
                            )
                        })
                        .when(state.can_write_active_library(), |bar| {
                            bar.child(
                                bar_button("delete-selected", "Delete Selected", style)
                                    .danger()
                                    .outline()
                                    .text_color(style.text_danger)
                                    .disabled(busy)
                                    .on_click(act(store, |s, cx| s.delete_selected(cx))),
                            )
                        })
                        .child(
                            bar_button("clear-selection", "Clear", style)
                                .on_click(act(store, |s, cx| s.cancel_selection(cx))),
                        ),
                ),
        )
}
