//! Media view (port of `App.tsx` `MediaLibraryView` + `LibrarySelector.tsx`):
//! the library select and collections on the left, search and zoom on top, the picture grid with
//! its selection bar and upload overlay, and the S3 library form.

use gpui::{
    div, prelude::*, px, App, ClickEvent, Context, Entity, FocusHandle, Focusable, Hsla,
    IntoElement, ScrollStrategy, SharedString, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{
    h_flex, v_flex, ActiveTheme, Disableable, Icon, IconName, Sizable,
    VirtualListScrollHandle,
};
use shade_io::AddS3LibraryParams;

use crate::media::ZOOM_LEVELS;
use crate::store::Store;
use crate::theme::{radius, spacing, Style, FONT_SIZE_XS};
use crate::views::frame_panel::{field_box, group_label};
use crate::views::media_panels::{COLLECTION_SIDEBAR_WIDTH, LIBRARY_HEADER_HEIGHT};
use crate::views::{media_grid, media_panels};
use shade_app::media_libraries::MediaLibrary;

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
    pub fn new(
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search names or tags"));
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
        let draft = state
            .media
            .s3_draft
            .as_ref()
            .map(|draft| draft.params.clone());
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
                    prefix: field(
                        params.prefix.as_deref().unwrap_or(""),
                        "optional/path",
                        false,
                    ),
                    access_key_id: field(&params.access_key_id, "", false),
                    secret_access_key: field(&params.secret_access_key, "", true),
                });
                let name = self.s3.as_ref().expect("just opened").name.clone();
                name.update(cx, |input, cx| input.focus(window, cx));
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

    pub fn start_rename(
        &mut self,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.read(cx).focus_handle(cx).focus(window, cx);
        let target = id.clone();
        let subscription =
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let name = input.read(cx).value().to_string();
                    let id = target.clone();
                    this.rename = None;
                    this.store
                        .update(cx, |s, cx| s.rename_collection(id, name, cx));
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
                .child(media_panels::collection_sidebar(self, state, &style, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .when(state.active_library.is_some(), |area| {
                            area.child(library_bar(self, state, &style))
                        })
                        .child(media_grid::grid_area(self, state, &style, cx)),
                )
                .into_any_element()
        };
        v_flex()
            .id("library-view")
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .child(body)
            .when_some(self.s3.as_ref(), |view, inputs| {
                view.child(s3_form(
                    &store,
                    inputs,
                    state
                        .media
                        .s3_draft
                        .as_ref()
                        .is_some_and(|d| d.library_id.is_some()),
                    &style,
                    cx,
                ))
            })
            .when(state.media.device_dialog, |view| {
                view.child(device_dialog(&store, state, &style))
            })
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

pub fn dot(color: Hsla) -> impl IntoElement {
    div().size(px(6.)).rounded_full().bg(color)
}

/// Library state as a status dot: refreshing, offline or remote.
pub fn library_indicator(library: &MediaLibrary) -> Option<Hsla> {
    if library.is_refreshing() {
        Some(theme_hex(SKY))
    } else if library.is_offline() {
        Some(theme_hex(AMBER))
    } else if library.is_peer() || library.is_camera() || library.is_s3() {
        Some(theme_hex(EMERALD))
    } else {
        None
    }
}

/// Search, progress of the running media job and zoom.
pub fn library_bar(view: &LibraryView, state: &Store, style: &Style) -> impl IntoElement {
    let store = &view.store;
    let zoom = state.tile_size_index;
    let progress = [
        &state.media.upload,
        &state.media.batch,
        &state.media.sync,
        &state.media.scan,
    ]
    .into_iter()
    .find_map(|progress| progress.as_ref())
    .map(|p| format!("{} ({}/{})", p.label, p.completed, p.total));
    h_flex()
        .w_full()
        .h(LIBRARY_HEADER_HEIGHT)
        .flex_shrink_0()
        .items_center()
        .gap(spacing::XS4)
        .px(spacing::XS3)
        .border_b_1()
        .border_color(style.border)
        .child(
            div().w(px(280.)).child(
                Input::new(&view.search)
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).text_color(style.text_faint)),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(style.text_faint)
                .children(progress),
        )
        .child(
            h_flex()
                .gap(px(2.))
                .child(
                    Button::new("zoom-out")
                        .ghost()
                        .icon(IconName::Minus)
                        .tooltip("Smaller tiles")
                        .disabled(zoom == 0)
                        .on_click(act(store, |s, cx| s.zoom_library(-1, cx))),
                )
                .child(
                    Button::new("zoom-in")
                        .ghost()
                        .icon(IconName::Plus)
                        .tooltip("Larger tiles")
                        .disabled(zoom + 1 == ZOOM_LEVELS.len())
                        .on_click(act(store, |s, cx| s.zoom_library(1, cx))),
                )
                .child(library_actions(store, state)),
        )
}

/// Icon of the kind of storage behind `library`.
pub fn library_icon(library: &MediaLibrary) -> IconName {
    if library.is_s3() {
        IconName::Globe
    } else if library.is_peer() || library.is_camera() {
        IconName::HardDrive
    } else {
        IconName::Folder
    }
}

/// Library row of the select menu: kind icon, name and status dot.
pub fn library_item(
    name: String,
    icon: IconName,
    indicator: Option<Hsla>,
    style: Style,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .w_full()
            .gap(spacing::XS4)
            .child(Icon::new(icon.clone()).text_color(style.text_muted))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .children(indicator.map(dot))
    })
}

/// Select box of the libraries; also holds adding libraries.
pub fn library_select(
    store: &Entity<Store>,
    state: &Store,
    style: &Style,
) -> impl IntoElement {
    let style = *style;
    let store = store.clone();
    let busy = state.media.busy;
    let active = state.active_library_entry().cloned();
    let libraries: Vec<(String, String, IconName, Option<Hsla>)> = state
        .libraries
        .iter()
        .map(|l| {
            (
                l.id.clone(),
                l.name.clone(),
                library_icon(l),
                library_indicator(l),
            )
        })
        .collect();
    let label: SharedString = active
        .as_ref()
        .map_or("Select Library".into(), |l| l.name.clone().into());
    let button = Button::new("library-select")
        .ghost()
        .w_full()
        .h(px(42.))
        .px(spacing::XS3)
        .tooltip("Switch library")
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(spacing::XS3)
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .size(px(28.))
                        .items_center()
                        .justify_center()
                        .rounded(radius::SM)
                        .bg(style.surface_active)
                        .text_color(style.text)
                        .child(Icon::new(
                            active.as_ref().map_or(IconName::Folder, library_icon),
                        )),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(
                            div()
                                .text_size(FONT_SIZE_XS)
                                .text_color(style.text_faint)
                                .child("Library"),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .gap(spacing::XS5)
                                .text_color(style.text)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(div().min_w_0().truncate().child(label))
                                .children(
                                    active.as_ref().and_then(library_indicator).map(dot),
                                ),
                        ),
                )
                .child(Icon::new(IconName::ChevronsUpDown).text_color(style.text_faint)),
        )
        .dropdown_menu(move |mut menu, _, _| {
            // As wide as the select box: the sidebar minus its padding and right
            // border, minus the menu's own border.
            let width = px(COLLECTION_SIDEBAR_WIDTH) - spacing::XS3 * 2. - px(3.);
            menu = menu.min_w(width).max_w(width).label("Libraries");
            for (id, name, icon, indicator) in &libraries {
                let id = id.clone();
                let selected = active.as_ref().is_some_and(|l| l.id == id);
                menu = menu.item(
                    library_item(name.clone(), icon.clone(), *indicator, style)
                        .checked(selected)
                        .on_click(act(&store, move |s, cx| {
                            s.select_library(id.clone(), cx)
                        })),
                );
            }
            menu.separator()
                .item(
                    PopupMenuItem::new("Add Directory Library")
                        .icon(IconName::Plus)
                        .disabled(busy)
                        .on_click(act(&store, |s, cx| s.add_directory_library(cx))),
                )
                .item(
                    PopupMenuItem::new("Add S3 Library")
                        .icon(IconName::Plus)
                        .disabled(busy)
                        .on_click(act(&store, |s, cx| s.open_s3_form(None, cx))),
                )
                .item(
                    PopupMenuItem::new("Add Device")
                        .icon(IconName::Plus)
                        .disabled(busy)
                        .on_click(act(&store, |s, cx| s.open_device_dialog(cx))),
                )
        });
    // The card's border and hover live on a wrapper: the button sets its own hover.
    div()
        .id("library-select-card")
        .w_full()
        .rounded(radius::MD)
        .border_1()
        .border_color(style.border_active)
        .bg(style.surface)
        .hover(|card| card.border_color(style.text_faint).bg(style.surface_hover))
        .child(button)
}

/// The "•••" menu of the active library.
pub fn library_actions(store: &Entity<Store>, state: &Store) -> impl IntoElement {
    let store = store.clone();
    let busy = state.media.busy;
    let active = state.active_library_entry().cloned();
    let sync_targets: Vec<(String, String)> = state
        .libraries
        .iter()
        .filter(|l| {
            Some(&l.id) != state.active_library.as_ref() && (l.is_s3() || l.is_peer())
        })
        .map(|l| (l.id.clone(), l.name.clone()))
        .collect();
    Button::new("library-actions")
        .ghost()
        .icon(IconName::Ellipsis)
        .tooltip("Library actions")
        .disabled(busy || active.is_none())
        .dropdown_menu(move |mut menu, window, cx| {
            let library = active
                .as_ref()
                .expect("actions are disabled without an active library");
            menu = menu.item(
                PopupMenuItem::new("Refresh")
                    .disabled(!library.can_refresh())
                    .on_click(act(&store, |s, cx| s.refresh_active_library(cx))),
            );
            if library.mode == "sync" {
                menu = menu.item(
                    PopupMenuItem::new("Disable Sync").on_click(act(&store, |s, cx| {
                        s.set_library_mode("browse", None, cx)
                    })),
                );
            } else if library.is_s3() || library.is_peer() {
                menu = menu.item(
                    PopupMenuItem::new("Enable Sync").on_click(act(&store, |s, cx| {
                        s.set_library_mode("sync", None, cx)
                    })),
                );
            } else if library.kind == "directory" && !sync_targets.is_empty() {
                let (store, targets) = (store.clone(), sync_targets.clone());
                menu =
                    menu.submenu("Sync to", window, cx, move |mut menu, _, _| {
                        for (id, name) in &targets {
                            let id = id.clone();
                            menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                                act(&store, move |s, cx| {
                                    s.set_library_mode("sync", Some(id.clone()), cx)
                                }),
                            ));
                        }
                        menu
                    });
            }
            if library.is_s3() {
                let id = library.id.clone();
                menu = menu.item(
                    PopupMenuItem::new("Edit S3 Library")
                        .on_click(act(&store, move |s, cx| {
                            s.open_s3_form(Some(id.clone()), cx)
                        })),
                );
            }
            menu.separator().item(
                PopupMenuItem::new("Remove Library")
                    .disabled(!library.removable)
                    .on_click(act(&store, |s, cx| s.remove_active_library(cx))),
            )
        })
}

/// The S3 library form as a dialog over the library view.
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
            .min_w_0()
            .gap(px(6.))
            .child(group_label(label, style))
            .child(field_box(style).child(Input::new(input).appearance(false).small()))
    };
    let pair = |a, b| h_flex().gap(spacing::XS4).child(a).child(b);
    let cancel = store.clone();
    let title = if editing {
        "Edit S3 Library"
    } else {
        "Add S3 Library"
    };
    dialog(
        "s3-dialog",
        title,
        store,
        Store::close_s3_form,
        style,
        |panel| {
            panel
                .child(field("Name", &inputs.name))
                .child(field("Endpoint", &inputs.endpoint))
                .child(pair(
                    field("Bucket", &inputs.bucket),
                    field("Region", &inputs.region),
                ))
                .child(field("Prefix", &inputs.prefix))
                .child(pair(
                    field("Access Key ID", &inputs.access_key_id),
                    field("Secret Access Key", &inputs.secret_access_key),
                ))
                .child(
                    h_flex()
                        .pt(spacing::XS4)
                        .justify_end()
                        .gap(spacing::XS4)
                        .child(Button::new("s3-cancel").ghost().label("Cancel").on_click(
                            move |_, _, cx| {
                                cancel.update(cx, |s, cx| s.close_s3_form(cx))
                            },
                        ))
                        .child(
                            Button::new("s3-submit")
                                .primary()
                                .label(if editing { "Save" } else { "Add Library" })
                                .disabled(store.read(cx).media.busy)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.submit_s3(cx)),
                                ),
                        ),
                )
        },
    )
}

/// Peers discovered on the local network that are not libraries yet; "Pair"
/// starts the pairing flow.
pub fn device_dialog(
    store: &Entity<Store>,
    state: &Store,
    style: &Style,
) -> impl IntoElement {
    let peers = state.suggested_peers();
    let busy = state.media.busy;
    let close = store.clone();
    dialog(
        "device-dialog",
        "Add Device",
        store,
        Store::close_device_dialog,
        style,
        |panel| {
            panel
                .children(peers.is_empty().then(|| {
                    div()
                        .py(spacing::XS3)
                        .text_color(style.text_faint)
                        .child("Searching for devices on your network…")
                }))
                .children(peers.into_iter().map(|peer| {
                    let id = peer.endpoint_id.clone();
                    h_flex()
                        .gap(spacing::XS3)
                        .child(
                            Icon::new(IconName::HardDrive).text_color(style.text_muted),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(style.text)
                                        .child(peer.name.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(FONT_SIZE_XS)
                                        .text_color(style.text_faint)
                                        .child(peer.endpoint_id.clone()),
                                ),
                        )
                        .child(
                            Button::new(SharedString::from(format!("pair-{id}")))
                                .small()
                                .label("Pair")
                                .disabled(busy)
                                .on_click(act(store, move |s, cx| {
                                    s.pair_peer(id.clone(), cx)
                                })),
                        )
                }))
                .child(h_flex().pt(spacing::XS4).justify_end().child(
                    Button::new("device-close").ghost().label("Close").on_click(
                        move |_, _, cx| {
                            close.update(cx, |s, cx| s.close_device_dialog(cx))
                        },
                    ),
                ))
        },
    )
}

/// Modal over the library view: `content` fills the panel below `title`.
/// Esc (with focus inside) or a click on the backdrop calls `close`.
pub fn dialog(
    id: &'static str,
    title: &'static str,
    store: &Entity<Store>,
    close: fn(&mut Store, &mut Context<Store>),
    style: &Style,
    content: impl FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>,
) -> gpui::Stateful<gpui::Div> {
    let escape = store.clone();
    let backdrop = store.clone();
    let panel = v_flex()
        .id(id)
        .w(px(440.))
        .p(spacing::XS2)
        .gap(spacing::XS3)
        .rounded(radius::LG)
        .border_1()
        .border_color(style.panel_border)
        .bg(style.panel)
        .shadow_lg()
        // Clicks inside the panel do not reach the backdrop.
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(move |event, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                escape.update(cx, close);
            }
        })
        .child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(style.text)
                .child(title),
        );
    div()
        .id("dialog-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::black().opacity(0.55))
        .occlude()
        .on_click(move |_, _, cx| backdrop.update(cx, close))
        .child(content(panel))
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
        .child(div().text_xs().text_color(style.text_faint).child("More libraries can be added from the library menu in the sidebar."))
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
