//! Media view (port of `App.tsx` `MediaLibraryView` + `LibrarySelector.tsx`):
//! the library bar on top, collections on the left, the picture grid with
//! its selection bar and upload overlay, and the S3 library form.

use gpui::{
    div, prelude::*, px, App, ClickEvent, Focusable, Context, Entity, FocusHandle, Hsla, IntoElement,
    ScrollStrategy, SharedString, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{h_flex, v_flex, ActiveTheme, Disableable, Sizable, VirtualListScrollHandle};
use shade_io::AddS3LibraryParams;

use crate::media::{DraggedLibrary, DraggedMedia, ZOOM_LEVELS};
use crate::store::Store;
use crate::theme::{radius, spacing, Style};
use crate::views::{media_grid, media_panels};

pub const SKY: u32 = 0x38bdf8;
pub const AMBER: u32 = 0xfbbf24;
pub const EMERALD: u32 = 0x34d399;
pub const BLUE: u32 = 0x60a5fa;

/// Inputs of the open S3 form, in `AddS3LibraryParams` field order.
pub struct S3Inputs {
    pub name: Entity<InputState>,
    pub endpoint: Entity<InputState>,
    pub bucket: Entity<InputState>,
    pub region: Entity<InputState>,
    pub prefix: Entity<InputState>,
    pub access_key_id: Entity<InputState>,
    pub secret_access_key: Entity<InputState>,
}

pub struct LibraryView {
    pub store: Entity<Store>,
    pub focus: FocusHandle,
    pub search: Entity<InputState>,
    pub scroll: VirtualListScrollHandle,
    pub last_focused: Option<String>,
    /// Thumbnails of the rows the grid rendered last; committed to the store
    /// after the frame (see `media_grid::grid_body`).
    pub rendered_thumbnails: Vec<String>,
    pub s3: Option<S3Inputs>,
    /// Collection being renamed inline.
    pub rename: Option<(String, Entity<InputState>, Subscription)>,
    pub _subscriptions: Vec<Subscription>,
}

impl LibraryView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search names or tags"));
        let subscriptions = vec![
            cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    this.store.update(cx, |s, cx| s.set_filter(&value, cx));
                }
            }),
            cx.observe_in(&store, window, |this, _, window, cx| this.sync(window, cx)),
        ];
        Self {
            store,
            focus: cx.focus_handle(),
            search,
            scroll: VirtualListScrollHandle::new(),
            last_focused: None,
            rendered_thumbnails: Vec::new(),
            s3: None,
            rename: None,
            _subscriptions: subscriptions,
        }
    }

    /// Follow the store: open/close the S3 form inputs and keep the keyboard
    /// focused tile in view.
    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.store.read(cx);
        let draft = state.media.s3_draft.as_ref().map(|draft| draft.params.clone());
        let focused = state.media.selection.focused.clone();
        let focused_row = focused.as_deref().and_then(|key| state.row_of(key));
        match (draft, self.s3.is_some()) {
            (Some(params), false) => {
                let mut field = |value: &str, placeholder: &str, masked: bool| {
                    let value = SharedString::from(value.to_owned());
                    let placeholder = SharedString::from(placeholder.to_owned());
                    cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(placeholder)
                            .masked(masked)
                            .default_value(value)
                    })
                };
                self.s3 = Some(S3Inputs {
                    name: field(params.name.as_deref().unwrap_or(""), "", false),
                    endpoint: field(&params.endpoint, "https://s3.example.com", false),
                    bucket: field(&params.bucket, "", false),
                    region: field(&params.region, "", false),
                    prefix: field(params.prefix.as_deref().unwrap_or(""), "optional/path", false),
                    access_key_id: field(&params.access_key_id, "", false),
                    secret_access_key: field(&params.secret_access_key, "", true),
                });
            }
            (None, true) => self.s3 = None,
            _ => {}
        }
        if focused != self.last_focused {
            self.last_focused = focused;
            if let Some(row) = focused_row {
                self.scroll.scroll_to_item(row, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }

    pub fn submit_s3(&mut self, cx: &mut Context<Self>) {
        let inputs = self.s3.as_ref().expect("S3 form is open");
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let optional = |value: String| (!value.is_empty()).then_some(value);
        let params = AddS3LibraryParams {
            name: optional(text(&inputs.name)),
            endpoint: text(&inputs.endpoint),
            bucket: text(&inputs.bucket),
            region: text(&inputs.region),
            prefix: optional(text(&inputs.prefix)),
            access_key_id: text(&inputs.access_key_id),
            secret_access_key: text(&inputs.secret_access_key),
        };
        self.store.update(cx, |s, cx| s.submit_s3_form(params, cx));
    }

    pub fn start_rename(&mut self, id: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.read(cx).focus_handle(cx).focus(window, cx);
        let target = id.clone();
        let subscription = cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                let name = input.read(cx).value().to_string();
                let id = target.clone();
                this.rename = None;
                this.store.update(cx, |s, cx| s.rename_collection(id, name, cx));
                cx.notify();
            }
        });
        self.rename = Some((id, input, subscription));
        cx.notify();
    }
}

impl Render for LibraryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let state = store.read(cx);
        let style = *cx.global::<Style>();
        let body = if state.libraries.is_empty() {
            add_first_library(&store, &style).into_any_element()
        } else {
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .when(state.active_library.is_some(), |row| {
                    row.child(media_panels::collection_sidebar(self, state, &style, cx))
                })
                .child(media_grid::grid_area(self, state, &style, cx))
                .into_any_element()
        };
        v_flex()
            .id("library-view")
            .size_full()
            .track_focus(&self.focus)
            .child(library_bar(self, state, &style, cx))
            .when_some(self.s3.as_ref(), |view, inputs| {
                view.child(s3_form(&store, inputs, state.media.s3_draft.as_ref().is_some_and(|d| d.library_id.is_some()), &style, cx))
            })
            .child(body)
    }
}

/// Route a click to a method on the store.
pub fn act(
    store: &Entity<Store>,
    f: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| store.update(cx, |s, cx| f(s, cx))
}

pub fn pill(id: impl Into<gpui::ElementId>, style: &Style) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .flex_shrink_0()
        .h(px(28.))
        .px(spacing::XS2)
        .gap(spacing::XS5)
        .rounded(radius::FULL)
        .border_1()
        .cursor_pointer()
        .text_color(style.text_muted)
}

pub fn dot(color: Hsla) -> impl IntoElement {
    div().size(px(6.)).rounded_full().bg(color)
}

/// Library tabs, suggested peers, add menu, search, zoom and actions.
pub fn library_bar(view: &LibraryView, state: &Store, style: &Style, cx: &Context<LibraryView>) -> impl IntoElement {
    let store = &view.store;
    let busy = state.media.busy;
    let active = state.active_library_entry();
    let tabs = state.libraries.iter().enumerate().map(|(index, library)| {
        let selected = state.active_library.as_ref() == Some(&library.id);
        let offline = library.is_offline();
        let copy_target = library.is_writable() && !selected;
        let indicator = if library.is_refreshing() {
            Some(theme_hex(SKY))
        } else if offline {
            Some(theme_hex(AMBER))
        } else if library.is_peer() || library.is_camera() || library.is_s3() {
            Some(theme_hex(EMERALD))
        } else {
            None
        };
        let id = library.id.clone();
        let drop_store = store.clone();
        let reorder_store = store.clone();
        let copy_id = library.id.clone();
        let name: SharedString = library.name.clone().into();
        let drag_name = name.clone();
        pill(("library-tab", index), style)
            .when(offline, |tab| tab.border_dashed())
            .map(|tab| match (selected, offline) {
                (true, true) => tab.border_color(theme_hex(AMBER).opacity(0.45)).bg(style.surface_active).text_color(style.text),
                (true, false) => tab.border_color(style.border_active).bg(style.surface_active).text_color(style.text),
                (false, true) => tab.border_color(theme_hex(AMBER).opacity(0.25)).bg(style.surface_subtle),
                (false, false) => tab
                    .border_color(style.border_subtle)
                    .bg(style.surface_subtle)
                    .hover(|tab| tab.border_color(style.border).text_color(style.text)),
            })
            .children(indicator.map(dot))
            .child(div().max_w(px(140.)).truncate().child(name))
            .on_click(act(store, move |s, cx| s.select_library(id.clone(), cx)))
            .when(copy_target, |tab| {
                tab.drag_over::<DraggedMedia>(|tab, _, _, _| {
                    tab.border_color(theme_hex(BLUE)).bg(theme_hex(BLUE).opacity(0.15))
                })
                .on_drop(move |dragged: &DraggedMedia, _, cx| {
                    let keys = dragged.keys.clone();
                    let copy_id = copy_id.clone();
                    drop_store.update(cx, |s, cx| s.copy_to_library(copy_id, keys, cx));
                })
            })
            .when(!library.is_pinned(), |tab| {
                tab.on_drag(DraggedLibrary { index, name: drag_name }, |dragged, _, _, cx| {
                    cx.new(|_| DragBadge { label: dragged.name.clone(), count: None })
                })
            })
            .drag_over::<DraggedLibrary>(|tab, _, _, _| tab.border_color(theme_hex(BLUE)))
            .on_drop(move |dragged: &DraggedLibrary, _, cx| {
                let from = dragged.index;
                reorder_store.update(cx, |s, cx| s.move_library(from, index, cx));
            })
    });
    let peers = state.suggested_peers().into_iter().map(|peer| {
        let peer_id = peer.endpoint_id.clone();
        pill(SharedString::from(format!("peer-{}", peer.endpoint_id)), style)
            .border_dashed()
            .border_color(style.border)
            .bg(style.surface_subtle)
            .hover(|tab| tab.border_color(style.border_active).text_color(style.text))
            .child(div().max_w(px(140.)).truncate().child(peer.name.clone()))
            .when(!busy, |tab| tab.on_click(act(store, move |s, cx| s.pair_peer(peer_id.clone(), cx))))
    });
    let add_store = store.clone();
    let add = Button::new("add-library")
        .ghost()
        .small()
        .label("+")
        .disabled(busy)
        .dropdown_menu(move |menu, _, _| {
            menu.item(PopupMenuItem::new("Directory").on_click(act(&add_store, |s, cx| s.add_directory_library(cx))))
                .item(PopupMenuItem::new("S3").on_click(act(&add_store, |s, cx| s.open_s3_form(None, cx))))
        });
    let zoom = state.tile_size_index;
    let progress = [&state.media.upload, &state.media.batch, &state.media.sync, &state.media.scan]
        .into_iter()
        .find_map(|progress| progress.as_ref())
        .map(|p| format!("{} ({}/{})", p.label, p.completed, p.total));
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(spacing::XS3)
        .p(spacing::XS2)
        .border_b_1()
        .border_color(style.border)
        .child(
            h_flex()
                .id("library-tabs")
                .flex_1()
                .min_w_0()
                .gap(spacing::XS4)
                .overflow_x_scroll()
                .children(tabs)
                .children(peers)
                .child(add),
        )
        .children(progress.map(|text| div().text_color(style.text_faint).child(text)))
        .when(active.is_some(), |bar| {
            bar.child(div().w(px(224.)).child(Input::new(&view.search).small()))
                .child(
                    h_flex()
                        .gap(px(2.))
                        .child(
                            Button::new("zoom-out")
                                .ghost()
                                .small()
                                .label("-")
                                .disabled(zoom == 0)
                                .on_click(act(store, |s, cx| s.zoom_library(-1, cx))),
                        )
                        .child(
                            Button::new("zoom-in")
                                .ghost()
                                .small()
                                .label("+")
                                .disabled(zoom + 1 == ZOOM_LEVELS.len())
                                .on_click(act(store, |s, cx| s.zoom_library(1, cx))),
                        ),
                )
        })
        .child(library_actions(store, state, cx))
}

/// The "•••" menu of the active library.
pub fn library_actions(store: &Entity<Store>, state: &Store, _: &Context<LibraryView>) -> impl IntoElement {
    let store = store.clone();
    let active = state.active_library_entry().cloned();
    let targets: Vec<(String, String)> = state
        .libraries
        .iter()
        .filter(|l| Some(&l.id) != state.active_library.as_ref() && (l.is_s3() || l.is_peer()))
        .map(|l| (l.id.clone(), l.name.clone()))
        .collect();
    Button::new("library-actions")
        .ghost()
        .small()
        .label("•••")
        .disabled(state.media.busy || active.is_none())
        .dropdown_menu(move |menu, _, _| {
            let Some(library) = active.as_ref() else {
                return menu;
            };
            let mut menu = menu.item(
                PopupMenuItem::new("Refresh")
                    .disabled(!library.can_refresh())
                    .on_click(act(&store, |s, cx| s.refresh_active_library(cx))),
            );
            if library.mode == "sync" {
                menu = menu.item(
                    PopupMenuItem::new("Disable Sync")
                        .on_click(act(&store, |s, cx| s.set_library_mode("browse", None, cx))),
                );
            } else if library.is_s3() || library.is_peer() {
                menu = menu.item(
                    PopupMenuItem::new("Enable Sync")
                        .on_click(act(&store, |s, cx| s.set_library_mode("sync", None, cx))),
                );
            } else if library.kind == "directory" && !targets.is_empty() {
                menu = menu.label("Sync to");
                for (id, name) in &targets {
                    let id = id.clone();
                    menu = menu.item(PopupMenuItem::new(name.clone()).on_click(act(&store, move |s, cx| {
                        s.set_library_mode("sync", Some(id.clone()), cx)
                    })));
                }
            }
            if library.is_s3() {
                let id = library.id.clone();
                menu = menu.item(
                    PopupMenuItem::new("Edit S3")
                        .on_click(act(&store, move |s, cx| s.open_s3_form(Some(id.clone()), cx))),
                );
            }
            menu.separator().item(
                PopupMenuItem::new("Remove Library")
                    .disabled(!library.removable)
                    .on_click(act(&store, |s, cx| s.remove_active_library(cx))),
            )
        })
}

pub fn s3_form(
    store: &Entity<Store>,
    inputs: &S3Inputs,
    editing: bool,
    style: &Style,
    cx: &Context<LibraryView>,
) -> impl IntoElement {
    let field = |label: &'static str, input: &Entity<InputState>| {
        v_flex()
            .flex_1()
            .min_w(px(160.))
            .gap(spacing::XS5)
            .child(div().text_color(style.text_faint).child(label))
            .child(Input::new(input).small())
    };
    v_flex()
        .mx(spacing::XS2)
        .mt(spacing::XS4)
        .p(spacing::XS3)
        .gap(spacing::XS3)
        .rounded(radius::LG)
        .border_1()
        .border_color(style.border_subtle)
        .bg(style.surface_header)
        .child(div().text_color(style.text_faint).child(if editing { "Edit S3 Library" } else { "S3 Library" }))
        .child(
            h_flex()
                .gap(spacing::XS3)
                .child(field("Name", &inputs.name))
                .child(field("Endpoint", &inputs.endpoint))
                .child(field("Bucket", &inputs.bucket)),
        )
        .child(
            h_flex()
                .gap(spacing::XS3)
                .child(field("Region", &inputs.region))
                .child(field("Prefix", &inputs.prefix))
                .child(field("Access Key ID", &inputs.access_key_id))
                .child(field("Secret Access Key", &inputs.secret_access_key)),
        )
        .child(
            h_flex()
                .gap(spacing::XS4)
                .child(
                    Button::new("s3-submit")
                        .small()
                        .label(if editing { "Save S3 Library" } else { "Add S3 Library" })
                        .disabled(store.read(cx).media.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.submit_s3(cx))),
                )
                .child(
                    Button::new("s3-cancel")
                        .ghost()
                        .small()
                        .label("Cancel")
                        .on_click(act(store, |s, cx| s.close_s3_form(cx))),
                ),
        )
}

pub fn add_first_library(store: &Entity<Store>, style: &Style) -> impl IntoElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(spacing::XS2)
        .child(div().text_color(style.text_faint).child("Media Library"))
        .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child("Add your first library"))
        .child(
            div()
                .max_w(px(384.))
                .text_color(style.text_faint)
                .child("Pick a folder with your images. Shade will index it and show it here in the media view."),
        )
        .child(
            Button::new("add-first-library")
                .small()
                .label("Add Library")
                .on_click(act(store, |s, cx| s.add_directory_library(cx))),
        )
        .child(div().text_xs().text_color(style.text_faint).child("You can also use the + button in the library bar."))
}

/// Floating badge that follows the cursor while dragging (`CollectionDragIndicator`).
pub struct DragBadge {
    pub label: SharedString,
    pub count: Option<usize>,
}

impl Render for DragBadge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.global::<Style>();
        h_flex()
            .ml(px(14.))
            .mt(px(14.))
            .gap(spacing::XS4)
            .px(spacing::XS3)
            .py(px(6.))
            .rounded(radius::MD)
            .border_1()
            .border_color(style.border_active)
            .bg(style.surface_header)
            .text_color(style.text)
            .text_size(crate::theme::FONT_SIZE)
            .children(self.count.map(|count| {
                div()
                    .px(px(6.))
                    .rounded_full()
                    .bg(style.button_fill_base)
                    .text_color(style.button_text_base)
                    .child(count.to_string())
            }))
            .child(self.label.clone())
            .shadow_lg()
            .text_color(cx.theme().foreground)
    }
}

pub fn theme_hex(hex: u32) -> Hsla {
    crate::theme::c(hex)
}
