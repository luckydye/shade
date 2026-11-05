//! Layer list at the top of the inspector (shade-ui Inspector.tsx
//! `DesktopLayerList`): add, select, rename, reorder by drag, show/hide,
//! delete, mask rows with thumbnail + remove, and the selected layer's
//! opacity. Text layers get the text style editor below the list.

use gpui::{
    div, img, prelude::*, px, Context, Entity, FontWeight, MouseButton, ObjectFit, SharedString,
    Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{h_flex, v_flex, Icon, Sizable};
use shade_app::editor::LayerEntryInfo;

use crate::store::Store;
use crate::theme::{radius, spacing, Style};
use crate::views::text_style::{TextStyleEditor, TextStyleLayout};

pub const ICON_SPARK: &[u8] = include_bytes!("../../assets/icons/spark.svg");
pub const ICON_TRASH: &[u8] = include_bytes!("../../assets/icons/trash.svg");
pub const ROW_HEIGHT: gpui::Pixels = px(32.);
pub const MASK_ROW_HEIGHT: gpui::Pixels = px(28.);
pub const ICON_SIZE: gpui::Pixels = px(16.);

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

pub struct LayersPanel {
    pub store: Entity<Store>,
    /// Inline rename in progress: layer index and its input.
    pub rename: Option<(usize, Entity<InputState>)>,
    pub opacity: Entity<SliderState>,
    pub text_style: Entity<TextStyleEditor>,
    pub _subscriptions: Vec<Subscription>,
}

impl LayersPanel {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let opacity = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.01));
        let text_style =
            cx.new(|cx| TextStyleEditor::new(store.clone(), TextStyleLayout::Inspector, window, cx));
        let target = store.clone();
        let subscriptions = vec![
            cx.subscribe(&opacity, move |_, _, event, cx| {
                let SliderEvent::Change(value) = event else {
                    return;
                };
                let value = value.start();
                target.update(cx, |s, cx| {
                    if let Some(idx) = s.selected_layer {
                        s.set_layer_opacity(idx, value, cx);
                    }
                });
            }),
            cx.observe_in(&store, window, |this: &mut Self, store, window, cx| {
                store.update(cx, |s, _| s.refresh_mask_thumbnails());
                let opacity = store.read(cx).selected_layer.and_then(|idx| {
                    store.read(cx).layer_info(idx).map(|l| l.opacity)
                });
                if let Some(opacity) = opacity {
                    if this.opacity.read(cx).value().start() != opacity {
                        this.opacity.update(cx, |s, cx| s.set_value(opacity, window, cx));
                    }
                }
                cx.notify();
            }),
        ];
        Self {
            store,
            rename: None,
            opacity,
            text_style,
            _subscriptions: subscriptions,
        }
    }

    pub fn start_rename(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let layer = self.store.read(cx).layer_info(idx).expect("renamed layer exists");
        let (name, placeholder) = (layer.name.clone().unwrap_or_default(), default_name(&layer.kind));
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name)
                .placeholder(placeholder)
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let subscription = cx.subscribe(&input, move |this: &mut Self, input, event, cx| {
            match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    if this.rename.as_ref().is_some_and(|(i, _)| *i == idx) {
                        this.rename = None;
                        let name = input.read(cx).value().to_string();
                        this.store.update(cx, |s, cx| s.rename_layer(idx, name, cx));
                    }
                }
                InputEvent::Change | InputEvent::Focus => {}
            }
        });
        self._subscriptions.push(subscription);
        self.rename = Some((idx, input));
        cx.notify();
    }

    pub fn render_layer_row(
        &self,
        idx: usize,
        layer: &LayerEntryInfo,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let store = &self.store;
        let movable = layer.kind != "image";
        let name: SharedString = display_name(layer).into();
        let renaming = self.rename.as_ref().filter(|(i, _)| *i == idx).map(|(_, input)| input);
        let name_cell = match renaming {
            Some(input) => Input::new(input).small().into_any_element(),
            None => div()
                .id(("layer-name", idx))
                .min_w_0()
                .flex_1()
                .truncate()
                .child(name.clone())
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if event.click_count() >= 2 {
                        this.start_rename(idx, window, cx);
                    } else {
                        this.store.update(cx, |s, cx| s.select_layer(idx, cx));
                    }
                }))
                .into_any_element(),
        };
        let grip = movable.then(|| {
            div()
                .id(("layer-grip", idx))
                .size(ICON_SIZE)
                .flex()
                .items_center()
                .justify_center()
                .cursor_grab()
                .text_color(style.text_faint)
                .child("⋮⋮")
                .on_drag(DraggedLayer { idx, name: name.clone() }, |drag, _, _, cx| {
                    cx.new(|_| drag.clone())
                })
        });
        let visible = layer.visible;
        let visibility = movable.then(|| {
            div()
                .id(("layer-visible", idx))
                .size(ICON_SIZE)
                .flex()
                .items_center()
                .justify_center()
                .text_color(if visible { style.text } else { style.text_faint })
                .child(if visible { "●" } else { "○" })
                .on_click({
                    let store = store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.set_layer_visible(idx, !visible, cx))
                })
        });
        let delete = movable.then(|| {
            div()
                .id(("layer-delete", idx))
                .size(ICON_SIZE)
                .text_color(style.text_faint)
                .hover(|s| s.text_color(style.text))
                .child(Icon::default().data(ICON_TRASH).size(ICON_SIZE))
                .on_click({
                    let store = store.clone();
                    move |_, _, cx| store.update(cx, |s, cx| s.delete_layer_at(idx, cx))
                })
        });
        let drop_store = store.clone();
        h_flex()
            .id(("layer", idx))
            .h(ROW_HEIGHT)
            .px(spacing::XS4)
            .gap(px(10.))
            .rounded(radius::XS4)
            .map(|row| {
                if selected {
                    row.bg(style.surface_item)
                        .text_color(style.text)
                        .border_1()
                        .border_color(style.border_active)
                } else {
                    row.text_color(style.text_muted).hover(|s| s.bg(style.surface_subtle))
                }
            })
            .child(div().w(ICON_SIZE).children(grip))
            .child(div().w(ICON_SIZE).children(visibility))
            .child(type_icon(layer, &style))
            .child(name_cell)
            .child(div().w(px(20.)).children(delete))
            .on_click({
                let store = store.clone();
                move |_, _, cx| store.update(cx, |s, cx| s.select_layer(idx, cx))
            })
            .drag_over::<DraggedLayer>(move |s, _, _, _| s.bg(style.surface_active))
            .on_drop(move |drag: &DraggedLayer, _, cx| {
                // Take the dropped-on row's slot; nothing goes below the image.
                let to = if drag.idx < idx { idx + 1 } else { idx };
                if to >= 1 {
                    drop_store.update(cx, |s, cx| s.move_layer(drag.idx, to, cx));
                }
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
            .kind
            .as_str();
        let label = match kind {
            "linear" => "Linear Mask",
            "radial" => "Radial Mask",
            "brush" => "Brush Mask",
            other => panic!("unknown mask kind: {other}"),
        };
        let thumbnail = state.layer_tools.mask_thumbnails.get(&idx).map(|(_, image)| {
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
        let remove_store = self.store.clone();
        h_flex()
            .id(("mask", idx))
            .ml(px(26.))
            .h(MASK_ROW_HEIGHT)
            .px(spacing::XS4)
            .gap(px(10.))
            .rounded(radius::XS4)
            .border_1()
            .map(|row| {
                if selected {
                    row.border_color(style.border_active)
                        .bg(style.surface_active)
                        .text_color(style.text)
                } else {
                    row.border_color(style.border_subtle)
                        .bg(style.surface)
                        .text_color(style.text_muted)
                }
            })
            .child(div().w(ICON_SIZE).text_color(style.border_active).child("↳"))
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
                    .id(("mask-remove", idx))
                    .w(px(20.))
                    .text_color(style.text_faint)
                    .hover(|s| s.text_color(style.text_danger))
                    .child("x")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        remove_store.update(cx, |s, cx| s.remove_mask(idx, cx));
                    }),
            )
            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.select_mask(idx, cx)))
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
        for (idx, layer) in stack.layers.iter().enumerate().rev() {
            let selected = state.selected_layer == Some(idx);
            rows.push(
                self.render_layer_row(idx, layer, selected && !mask_selected, cx)
                    .into_any_element(),
            );
            if layer.has_mask {
                rows.push(
                    self.render_mask_row(idx, layer, selected && mask_selected, state, cx)
                        .into_any_element(),
                );
            }
        }
        let add_store = self.store.clone();
        let text_store = self.store.clone();
        let add_row = |id: &'static str, label: &'static str, icon: gpui::AnyElement| {
            h_flex()
                .id(id)
                .h(px(28.))
                .px(spacing::XS4)
                .gap(px(10.))
                .rounded(radius::XS4)
                .text_color(style.text_faint)
                .hover(|s| s.bg(style.surface_subtle).text_color(style.text_muted))
                .child(div().w(ICON_SIZE).child("+"))
                .child(icon)
                .child(label)
        };
        let selected = state
            .selected_layer
            .and_then(|idx| Some((idx, stack.layers.get(idx)?)))
            .filter(|(_, layer)| layer.kind != "image");
        let opacity = selected.map(|(_, layer)| {
            v_flex()
                .gap(spacing::XS5)
                .px(spacing::XS4)
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_color(style.text_strong).child("Opacity"))
                        .child(
                            div()
                                .text_color(style.text_muted)
                                .child(format!("{}%", (layer.opacity * 100.0).round())),
                        ),
                )
                .child(Slider::new(&self.opacity))
        });
        let text_style = selected
            .filter(|(_, layer)| layer.kind == "text")
            .map(|_| self.text_style.clone());
        v_flex()
            .gap(spacing::XS4)
            .child(
                v_flex()
                    .gap(spacing::XS5)
                    .child(
                        add_row(
                            "add-adjustment",
                            "Add Adjustment",
                            Icon::default().data(ICON_SPARK).size(ICON_SIZE).into_any_element(),
                        )
                        .on_click(move |_, _, cx| {
                            add_store.update(cx, |s, cx| s.add_adjustment_layer(cx))
                        }),
                    )
                    .child(
                        add_row("add-text", "Add Text", type_glyph("T", &style).into_any_element())
                            .on_click(move |_, _, cx| {
                                text_store.update(cx, |s, cx| {
                                    s.set_layer_tool(crate::layer_tools::LayerTool::Text, cx)
                                })
                            }),
                    )
                    .children(rows),
            )
            .children(opacity)
            .children(text_style)
    }
}

pub fn default_name(kind: &str) -> &'static str {
    match kind {
        "image" => "Image",
        "adjustment" => "Adjustment",
        "text" => "Text",
        other => panic!("unknown layer kind: {other}"),
    }
}

pub fn display_name(layer: &LayerEntryInfo) -> String {
    layer
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| default_name(&layer.kind).to_string(), str::to_string)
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

pub fn type_icon(layer: &LayerEntryInfo, style: &Style) -> gpui::AnyElement {
    match layer.kind.as_str() {
        "adjustment" => div()
            .text_color(style.text_faint)
            .child(Icon::default().data(ICON_SPARK).size(ICON_SIZE))
            .into_any_element(),
        "text" => type_glyph("T", &style).into_any_element(),
        _ => div()
            .size(ICON_SIZE)
            .rounded(radius::XS5)
            .border_1()
            .border_color(style.border)
            .into_any_element(),
    }
}
