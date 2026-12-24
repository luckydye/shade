//! Layer list at the top of the inspector (shade-web Inspector.tsx
//! `DesktopLayerList`): add, select, rename, reorder by drag, show/hide,
//! delete, mask rows with thumbnail, invert and remove. The selected layer's
//! opacity is a row of the inspector (`Inspector::opacity_row`).
use shade_app::editor::{LayerKind, MaskKind};

use gpui::{
    div, img, prelude::*, px, Context, Entity, FontWeight, MouseButton, ObjectFit,
    SharedString, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::PopupMenuItem;
use gpui_component::scroll::ScrollableElement;
use gpui_component::tooltip::Tooltip;
use crate::views::menu::AnimatedDropdownMenu;
use gpui_component::{h_flex, v_flex, Disableable, Icon, IconName, Sizable};
use shade_app::editor::LayerEntryInfo;

use shade_gpui::icons::{ICON_IMAGE, ICON_MASK_INVERT, ICON_TRASH};
use shade_gpui::store::Store;
use shade_gpui::theme::{radius, spacing, Style};
use shade_gpui::widgets::raised;

pub const ROW_HEIGHT: gpui::Pixels = px(28.);
pub const MASK_ROW_HEIGHT: gpui::Pixels = px(28.);
pub const ICON_SIZE: gpui::Pixels = px(14.);
/// Left inset of a group's member rows.
pub const GROUP_INDENT: gpui::Pixels = px(16.);

/// Drag payload of a layer row; also renders as the drag preview.
#[derive(Clone)]
pub struct DraggedLayer {
    pub idx: usize,
    pub name: SharedString,
}

impl Render for DraggedLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = *cx.global::<Style>();
        div()
            .px(spacing::XS4)
            .py(spacing::XS5)
            .rounded(radius::XS4)
            .bg(style.surface_item)
            .text_color(style.text)
            .opacity(0.8)
            .child(self.name.clone())
    }
}

/// Drag payload of a mask row: dropped on another layer it moves there, with
/// Alt held it is copied. Renders as the drag preview.
#[derive(Clone)]
pub struct DraggedMask {
    pub idx: usize,
    pub label: SharedString,
}

impl Render for DraggedMask {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let action = if window.modifiers().alt { "Copy" } else { "Move" };
        div()
            .px(spacing::XS4)
            .py(spacing::XS5)
            .rounded(radius::XS4)
            .bg(style.surface_item)
            .text_color(style.text)
            .opacity(0.8)
            .child(format!("{action} {}", self.label))
    }
}

/// Drop `drag`'s mask on layer `to`: Alt copies it, otherwise it moves.
fn drop_mask(store: &Entity<Store>, drag: &DraggedMask, to: usize, window: &Window, cx: &mut gpui::App) {
    let copy = window.modifiers().alt;
    store.update(cx, |s, cx| s.transfer_mask(drag.idx, to, copy, cx));
}

pub struct LayersPanel {
    pub store: Entity<Store>,
    /// Inline rename in progress: layer index and its input.
    pub rename: Option<(usize, Entity<InputState>)>,
    pub _subscriptions: Vec<Subscription>,
}

impl LayersPanel {
    pub fn new(store: Entity<Store>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![cx.observe(&store, |_, store, cx| {
            store.update(cx, |s, _| s.refresh_mask_thumbnails());
            cx.notify();
        })];
        Self {
            store,
            rename: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn start_rename(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layer = self
            .store
            .read(cx)
            .layer_info(idx)
            .expect("renamed layer exists");
        let (name, placeholder) = (
            layer.name.clone().unwrap_or_default(),
            default_name(layer.kind),
        );
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name)
                .placeholder(placeholder)
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let subscription = cx.subscribe(
            &input,
            move |this: &mut Self, input, event, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    if this.rename.as_ref().is_some_and(|(i, _)| *i == idx) {
                        this.rename = None;
                        let name = input.read(cx).value().to_string();
                        this.store.update(cx, |s, cx| s.rename_layer(idx, name, cx));
                    }
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        self._subscriptions.push(subscription);
        self.rename = Some((idx, input));
        cx.notify();
    }

    pub fn render_layer_row(
        &self,
        idx: usize,
        layer: &LayerEntryInfo,
        selected: bool,
        group_hidden: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let store = &self.store;
        let movable = !layer.base;
        let collapsed = layer.collapsed;
        let chevron = (layer.kind == LayerKind::Group).then(|| {
            let store = store.clone();
            div()
                .id(("group-toggle", idx))
                .flex()
                .items_center()
                .text_color(style.text_faint)
                .hover(|s| s.text_color(style.text))
                .child(
                    Icon::new(if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .size(ICON_SIZE),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    store.update(cx, |s, cx| s.set_group_collapsed(idx, !collapsed, cx))
                })
        });
        let name: SharedString = display_name(layer).into();
        let renaming = self
            .rename
            .as_ref()
            .filter(|(i, _)| *i == idx)
            .map(|(_, input)| input);
        let name_cell = match renaming {
            Some(input) => Input::new(input).small().into_any_element(),
            None => div()
                .id(("layer-name", idx))
                .min_w_0()
                .flex_1()
                .truncate()
                .child(name.clone())
                .on_click(cx.listener(
                    move |this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() >= 2 {
                            this.start_rename(idx, window, cx);
                        } else {
                            this.store.update(cx, |s, cx| s.select_layer(s.layer_id_at(idx), cx));
                        }
                    },
                ))
                .into_any_element(),
        };
        let visible = layer.visible;
        let visibility = movable.then(|| {
            div()
                .id(("layer-visible", idx))
                .flex()
                .items_center()
                .text_color(if visible {
                    style.text_muted
                } else {
                    style.text_faint
                })
                .hover(|s| s.text_color(style.text))
                .child(
                    Icon::new(if visible {
                        IconName::Eye
                    } else {
                        IconName::EyeOff
                    })
                    .size(ICON_SIZE),
                )
                .on_click({
                    let store = store.clone();
                    move |_, _, cx| {
                        cx.stop_propagation();
                        store.update(cx, |s, cx| s.set_layer_visible(idx, !visible, cx))
                    }
                })
        });
        let drop_store = store.clone();
        let mask_drop_store = store.clone();
        h_flex()
            .id(("layer", idx))
            .h(ROW_HEIGHT)
            .px(px(8.))
            .when(layer.grouped, |row| row.ml(GROUP_INDENT))
            .when(group_hidden, |row| row.opacity(0.5))
            .gap(spacing::XS4)
            .rounded(radius::SM)
            .map(|row| {
                if selected {
                    raised(row, style.cap, style).text_color(style.text)
                } else {
                    row.text_color(style.text_muted)
                        .hover(|s| s.bg(style.slider_track).text_color(style.text))
                }
            })
            // Movable layers toggle visibility here; the image layer shows its kind.
            .child(
                div()
                    .w(ICON_SIZE)
                    .flex_shrink_0()
                    .children(visibility)
                    .when(!movable, |slot| {
                        slot.text_color(style.text_faint)
                            .child(Icon::default().data(ICON_IMAGE).size(ICON_SIZE))
                    }),
            )
            .children(chevron)
            .child(name_cell)
            .when(layer.kind == LayerKind::Text, |row| {
                row.child(type_glyph("T", &style))
            })
            .when(movable, |row| {
                row.on_drag(
                    DraggedLayer {
                        idx,
                        name: name.clone(),
                    },
                    |drag, _, _, cx| cx.new(|_| drag.clone()),
                )
            })
            .on_click({
                let store = store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.select_layer(s.layer_id_at(idx), cx))
            })
            .drag_over::<DraggedLayer>(move |s, _, _, _| s.bg(style.surface_active))
            .on_drop(move |drag: &DraggedLayer, _, cx| {
                // Take the dropped-on row's slot; nothing goes below the image.
                let to = if drag.idx < idx { idx + 1 } else { idx };
                if to >= 1 {
                    drop_store.update(cx, |s, cx| s.move_layer(drag.idx, to, cx));
                }
            })
            .drag_over::<DraggedMask>(move |s, drag: &DraggedMask, _, _| {
                if drag.idx == idx {
                    s
                } else {
                    s.bg(style.surface_active)
                }
            })
            .on_drop(move |drag: &DraggedMask, window, cx| {
                drop_mask(&mask_drop_store, drag, idx, window, cx)
            })
    }

    pub fn render_mask_row(
        &self,
        idx: usize,
        layer: &LayerEntryInfo,
        selected: bool,
        state: &Store,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let kind = layer
            .mask_params
            .as_ref()
            .expect("masked layer has mask params")
            .kind;
        let label = match kind {
            MaskKind::Linear => "Linear Mask",
            MaskKind::Radial => "Radial Mask",
            MaskKind::Brush => "Brush Mask",
            MaskKind::Subject => "Subject Mask",
        };
        let thumbnail = state
            .layer_tools
            .mask_thumbnails
            .get(&idx)
            .map(|(_, image)| {
                img(image.clone())
                    .size(ICON_SIZE)
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            });
        let badge = thumbnail.unwrap_or_else(|| {
            div()
                .size(ICON_SIZE)
                .rounded(radius::XS5)
                .border_1()
                .border_color(style.border)
                .text_color(style.text_faint)
                .text_size(px(9.))
                .flex()
                .items_center()
                .justify_center()
                .child("M")
                .into_any_element()
        });
        let store = self.store.clone();
        let drop_store = self.store.clone();
        let remove_store = self.store.clone();
        let invert_store = self.store.clone();
        let invert_tooltip = if layer.mask_inverted {
            "Mask is inverted (click to restore)"
        } else {
            "Invert mask"
        };
        h_flex()
            .id(("mask", idx))
            .ml(px(26.) + if layer.grouped { GROUP_INDENT } else { px(0.) })
            .h(MASK_ROW_HEIGHT)
            .px(spacing::XS4)
            .gap(px(10.))
            .rounded(radius::XS4)
            .border_1()
            .map(|row| {
                if selected {
                    raised(row, style.cap, style)
                        .border_color(style.border_active)
                        .text_color(style.text)
                } else {
                    row.border_color(style.border_subtle)
                        .bg(style.surface)
                        .text_color(style.text_muted)
                }
            })
            .child(
                div()
                    .w(ICON_SIZE)
                    .text_color(style.border_active)
                    .child("↳"),
            )
            .child(badge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(
                div()
                    .id(("mask-invert", idx))
                    .w(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(if layer.mask_inverted {
                        style.text
                    } else {
                        style.text_faint
                    })
                    .hover(|s| s.text_color(style.text))
                    .child(Icon::default().data(ICON_MASK_INVERT).size_4())
                    .tooltip(move |window, cx| {
                        Tooltip::new(invert_tooltip).build(window, cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        invert_store
                            .update(cx, |s, cx| s.toggle_mask_inverted(idx, cx));
                    }),
            )
            .child(
                div()
                    .id(("mask-remove", idx))
                    .w(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(style.text_faint)
                    .hover(|s| s.text_color(style.text_danger))
                    .child(Icon::default().data(ICON_TRASH).size_4())
                    .tooltip(|window, cx| Tooltip::new("Remove mask").build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        remove_store.update(cx, |s, cx| s.remove_mask(idx, cx));
                    }),
            )
            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.select_mask(s.layer_id_at(idx), cx)))
            .on_drag(
                DraggedMask {
                    idx,
                    label: label.into(),
                },
                |drag, _, _, cx| cx.new(|_| drag.clone()),
            )
            // Dropping another layer's mask here replaces this one.
            .drag_over::<DraggedMask>(move |s, drag: &DraggedMask, _, _| {
                if drag.idx == idx {
                    s
                } else {
                    s.border_color(style.border_active)
                }
            })
            .on_drop(move |drag: &DraggedMask, window, cx| {
                drop_mask(&drop_store, drag, idx, window, cx)
            })
    }
}

impl Render for LayersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.store.read(cx);
        let style = *cx.global::<Style>();
        let Some(stack) = &state.stack else {
            return v_flex();
        };
        let mask_selected = state.layer_tools.mask_selected;
        let mut rows = Vec::new();
        // Header of the group the rows walked so far belong to (top to bottom).
        let mut group: Option<&LayerEntryInfo> = None;
        for (idx, layer) in stack.layers.iter().enumerate().rev() {
            if layer.kind == LayerKind::Group {
                group = Some(layer);
            } else if !layer.grouped {
                group = None;
            }
            let member_of = group.filter(|_| layer.grouped);
            if member_of.is_some_and(|g| g.collapsed) {
                continue;
            }
            let group_hidden = member_of.is_some_and(|g| !g.visible);
            let selected = state.selected_index() == Some(idx);
            rows.push(
                self.render_layer_row(
                    idx,
                    layer,
                    selected && !mask_selected,
                    group_hidden,
                    cx,
                )
                .into_any_element(),
            );
            if layer.has_mask {
                rows.push(
                    self.render_mask_row(
                        idx,
                        layer,
                        selected && mask_selected,
                        state,
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        let selected = state
            .selected_index()
            .and_then(|idx| Some((idx, stack.layers.get(idx)?)))
            .filter(|(_, layer)| !layer.base);
        let count = stack.layers.len();
        let store = self.store.clone();
        let tool = |id: &'static str, icon: IconName, tooltip: &'static str| {
            Button::new(id).ghost().small().icon(icon).tooltip(tooltip)
        };
        let step = |id, icon, tooltip, up: bool, enabled: bool| {
            let (store, idx) = (store.clone(), selected.map(|(idx, _)| idx));
            tool(id, icon, tooltip)
                .disabled(!enabled)
                .on_click(move |_, _, cx| {
                    let idx = idx.expect("move needs a selection");
                    store.update(cx, |s, cx| s.step_layer(idx, up, cx))
                })
        };
        // Bottom index of the selected block (a group spans its members).
        let block_start = |idx: usize| {
            let mut start = idx;
            if stack.layers[idx].kind == LayerKind::Group {
                while start > 0 && stack.layers[start - 1].grouped {
                    start -= 1;
                }
            }
            start
        };
        let can_up =
            selected.is_some_and(|(idx, layer)| layer.grouped || idx + 1 < count);
        let can_down =
            selected.is_some_and(|(idx, layer)| layer.grouped || block_start(idx) > 1);
        let groupable = selected
            .filter(|(_, layer)| !layer.grouped && layer.kind != LayerKind::Group)
            .map(|(idx, _)| idx);
        let group_header = selected
            .filter(|(_, layer)| layer.kind == LayerKind::Group)
            .map(|(idx, _)| idx);
        let add_store = store.clone();
        let delete_store = store.clone();
        let auto_store = store.clone();
        let header = h_flex()
            .h(px(28.))
            .pl(px(4.))
            .gap(px(2.))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(style.text)
                    .child("Layers"),
            )
            .child(
                Button::new("layer-auto")
                    .ghost()
                    .small()
                    .label("Auto")
                    .tooltip("Auto edit (average of your edits)")
                    .on_click(move |_, _, cx| {
                        auto_store.update(cx, |s, cx| s.auto_edit(cx))
                    }),
            )
            .child(
                tool("layer-add", IconName::Plus, "Add layer").dropdown_menu(
                    move |menu, _, _| {
                        let (adjustment, text, image, group) = (
                            add_store.clone(),
                            add_store.clone(),
                            add_store.clone(),
                            add_store.clone(),
                        );
                        let menu = menu
                            .item(PopupMenuItem::new("Adjustment Layer").on_click(
                                move |_, _, cx| {
                                    adjustment
                                        .update(cx, |s, cx| s.add_adjustment_layer(cx))
                                },
                            ))
                            .item(PopupMenuItem::new("Text Layer").on_click(
                                move |_, _, cx| {
                                    text.update(cx, |s, cx| {
                                        s.set_tool(shade_gpui::canvas::Tool::Text, cx)
                                    })
                                },
                            ))
                            .item(PopupMenuItem::new("Image Layer…").on_click(
                                move |_, _, cx| {
                                    image.update(cx, |s, cx| s.add_image_layer_file(cx))
                                },
                            ));
                        match group_header {
                            Some(group_idx) => {
                                menu.item(PopupMenuItem::new("Ungroup").on_click(
                                    move |_, _, cx| {
                                        group.update(cx, |s, cx| s.ungroup(group_idx, cx))
                                    },
                                ))
                            }
                            None => menu.item(
                                PopupMenuItem::new("Group Selected Layer")
                                    .disabled(groupable.is_none())
                                    .on_click(move |_, _, cx| {
                                        group.update(cx, |s, cx| {
                                            s.group_selected_layer(cx)
                                        })
                                    }),
                            ),
                        }
                    },
                ),
            )
            .child(step("layer-up", IconName::ArrowUp, "Move up", true, can_up))
            .child(step(
                "layer-down",
                IconName::ArrowDown,
                "Move down",
                false,
                can_down,
            ))
            .child(
                Button::new("layer-delete")
                    .ghost()
                    .small()
                    .icon(Icon::default().data(ICON_TRASH))
                    .tooltip("Delete layer")
                    .disabled(selected.is_none())
                    .on_click(move |_, _, cx| {
                        delete_store.update(cx, |s, cx| s.delete_layer(cx))
                    }),
            );
        // The header stays put; only the rows scroll once the panel's height
        // (capped by the inspector) runs out.
        v_flex()
            .min_h_0()
            .gap(spacing::XS5)
            .child(header.flex_none())
            .child(
                div()
                    .id("layer-rows")
                    .min_h_0()
                    .flex_shrink(1.)
                    .overflow_y_scrollbar()
                    .child(v_flex().gap(px(2.)).children(rows)),
            )
    }
}

pub fn default_name(kind: LayerKind) -> &'static str {
    match kind {
        LayerKind::Image => "Image",
        LayerKind::Adjustment => "Adjustment",
        LayerKind::Text => "Text",
        LayerKind::Group => "Group",
    }
}

pub fn display_name(layer: &LayerEntryInfo) -> String {
    layer
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| default_name(layer.kind).to_string(), str::to_string)
}

pub fn type_glyph(glyph: &'static str, style: &Style) -> impl IntoElement {
    div()
        .size(ICON_SIZE)
        .flex()
        .items_center()
        .justify_center()
        .text_color(style.text_faint)
        .child(glyph)
}
