//! Inspector panel (port of the desktop half of `Inspector.tsx`): an Edit /
//! Presets switch on top. Edit shows the layers panel and the selected layer's
//! controls (adjustment sections, or artboard + image info for the image layer,
//! or the text style editor); Presets shows the document-wide presets and
//! snapshots.
//!
//! The view owns UI-only state (HSL tab, scope toggle, the active drag, the
//! value being typed) and the histogram / vectorscope cache; edits go through
//! `Store`.

use std::sync::Arc;

use crate::views::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui::{
    canvas, div, prelude::*, px, AnyElement, AnyView, App, Context, DispatchPhase,
    Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, RenderImage, SharedString, Subscription, Task, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{h_flex, v_flex, Icon, IconName, Selectable, Sizable};
use shade_app::editor::AdjustmentValues;
use shade_canvas::curve::{is_endpoint_point, normalize_interior_point, ControlPoint};
use shade_canvas::scope::{rgb_to_scope_vector, WheelGeometry, SCOPE_TARGETS};

use crate::adjustments::{
    AdjustmentField, ColorZone, CurveKind, HslChannel, ICON_PICKER, ICON_RESET,
    ICON_VECTORSCOPE,
};
use crate::inspector_state::{
    color_wheel_image, hsl_wheel_points, PreviewScopes, COLOR_WHEEL_SIZE, WHEEL_SIZE,
};
use crate::store::Store;
use crate::theme::{c, radius, spacing, Style, FONT_SIZE_SM};
use crate::views::frame_panel::{field_box, group_label, FramePanel};
use crate::views::inspector_widgets::{
    color_wheel, curve_editor, curve_position, hsl_wheel, slider_bar, ColorWheelGeometry,
    ColorWheelView, CurveView, SliderBar, WheelView, CURVE_HEIGHT, CURVE_HIT_RADIUS,
    TONE_CURVE_SIZE, WHEEL_HIT_RADIUS,
};
use crate::views::layers_panel::LayersPanel;
use crate::views::presets_panel::PresetsPanel;
use crate::views::text_style::{TextStyleEditor, TextStyleLayout};
use crate::views::toolbar::{segmented, Segment};

pub const INSPECTOR_WIDTH_PX: f32 = 280.;
pub const INSPECTOR_WIDTH: Pixels = px(INSPECTOR_WIDTH_PX);
/// Gap between the floating panels and the window edges.
pub const PANEL_INSET_PX: f32 = 12.;
pub const PANEL_INSET: Pixels = px(PANEL_INSET_PX);
/// Pointer travel before a value label press becomes a scrub (`FluidInput`).
pub const SCRUB_THRESHOLD: f32 = 10.;

/// The pointer interaction in progress.
pub enum Drag {
    /// Slider track: relative drag; alt = 10× finer.
    Slider {
        field: AdjustmentField,
        start_x: f32,
        start_value: f32,
        width: f32,
        fine: bool,
    },
    /// Value label: scrub after `SCRUB_THRESHOLD` px (shift = finer); a press
    /// without scrubbing starts typing.
    Scrub {
        field: AdjustmentField,
        start_x: f32,
        start_value: f32,
        scrubbing: bool,
    },
    /// Opacity bar of the selected layer: relative drag.
    Opacity {
        layer_idx: usize,
        start_x: f32,
        start_value: f32,
        width: f32,
    },
    Curve {
        kind: CurveKind,
        others: Vec<ControlPoint>,
        start: ControlPoint,
        current: ControlPoint,
        pointer: gpui::Point<Pixels>,
        size: gpui::Size<Pixels>,
    },
    Wheel {
        channel: HslChannel,
        start: (f64, f64),
        angle: f64,
        pointer: gpui::Point<Pixels>,
        constrained: bool,
    },
    /// Color wheel puck: follows the pointer relatively.
    WheelPuck {
        zone: ColorZone,
        start: (f32, f32),
        pointer: gpui::Point<Pixels>,
        /// Pixels per unit of puck travel.
        scale: f32,
    },
}

#[derive(Clone, Copy, PartialEq)]
pub enum InspectorTab {
    Edit,
    Presets,
}

pub struct Inspector {
    pub store: Entity<Store>,
    pub tab: InspectorTab,
    pub hsl_channel: HslChannel,
    pub hsl_scope: bool,
    pub drag: Option<Drag>,
    /// Titles of the folded sections.
    pub collapsed: Vec<&'static str>,
    pub scopes: Option<PreviewScopes>,
    /// Scopes being computed in the background.
    pub scopes_task: Option<Task<()>>,
    /// Replaced scope bitmaps still in the sprite atlas.
    pub dropped: Vec<Arc<RenderImage>>,
    /// Value label being typed into.
    pub editing: Option<(AdjustmentField, Entity<InputState>, Subscription)>,
    pub background: Entity<ColorPickerState>,
    /// Panels owned by other features.
    pub layers_panel: AnyView,
    pub presets_panel: AnyView,
    pub text_editor: AnyView,
    pub frame_panel: Entity<FramePanel>,
    pub _subscriptions: Vec<Subscription>,
}

impl Inspector {
    pub fn new(
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let background = cx.new(|cx| ColorPickerState::new(window, cx));
        let presets_panel = cx
            .new(|cx| PresetsPanel::new(store.clone(), window, cx))
            .into();
        let frame_panel = cx.new(|cx| FramePanel::new(store.clone(), window, cx));
        let layers_panel = cx
            .new(|cx| LayersPanel::new(store.clone(), window, cx))
            .into();
        let text_editor = cx
            .new(|cx| {
                TextStyleEditor::new(
                    store.clone(),
                    TextStyleLayout::Inspector,
                    window,
                    cx,
                )
            })
            .into();
        let target = store.clone();
        let subscriptions = vec![
            cx.subscribe(&background, move |_, _, event: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                let rgba = color.to_rgb();
                target.update(cx, |s, cx| {
                    s.set_background(Some([rgba.r, rgba.g, rgba.b, 1.0]), cx)
                });
            }),
            cx.observe_in(&store, window, |this: &mut Self, store, window, cx| {
                this.sync(&store, window, cx);
                cx.notify();
            }),
        ];
        Self {
            store,
            tab: InspectorTab::Edit,
            hsl_channel: HslChannel::Red,
            hsl_scope: false,
            drag: None,
            collapsed: Vec::new(),
            scopes: None,
            scopes_task: None,
            dropped: Vec::new(),
            editing: None,
            background,
            layers_panel,
            presets_panel,
            text_editor,
            frame_panel,
            _subscriptions: subscriptions,
        }
    }

    /// Follow the store: rebuild scopes for a new preview frame, mirror the
    /// artboard background into the color picker.
    pub fn sync(
        &mut self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = store.read(cx);
        let generation = state.preview.as_ref().map(|p| p.generation);
        let stale = self.scopes.as_ref().is_none_or(|s| {
            Some(s.generation) != generation || s.wheel.is_some() != self.hsl_scope
        });
        // One computation at a time; when it lands, `sync` runs again and picks
        // up whatever preview is current by then.
        if stale && self.scopes_task.is_none() {
            match state.preview.as_ref() {
                None => self.replace_scopes(None),
                Some(preview) => {
                    let (image, generation, with_wheel) =
                        (preview.image.clone(), preview.generation, self.hsl_scope);
                    let scopes = cx.background_executor().spawn(async move {
                        PreviewScopes::new(&image, generation, with_wheel)
                    });
                    self.scopes_task =
                        Some(cx.spawn_in(window, async move |this, cx| {
                            let scopes = scopes.await;
                            this.update_in(cx, |this, window, cx| {
                                this.scopes_task = None;
                                this.replace_scopes(Some(scopes));
                                let store = this.store.clone();
                                this.sync(&store, window, cx);
                                cx.notify();
                            })
                            .ok();
                        }));
                }
            }
        }
        let background = state.stack.as_ref().and_then(|s| s.background_color);
        if let Some([r, g, b, a]) = background {
            let color: Hsla = gpui::Rgba { r, g, b, a }.into();
            if self.background.read(cx).value() != Some(color) {
                self.background
                    .update(cx, |p, cx| p.set_value(color, window, cx));
            }
        }
    }

    pub fn replace_scopes(&mut self, scopes: Option<PreviewScopes>) {
        if let Some(wheel) =
            std::mem::replace(&mut self.scopes, scopes).and_then(|s| s.wheel)
        {
            self.dropped.push(wheel);
        }
    }

    // ── Drags ────────────────────────────────────────────────────────────

    pub fn drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let x = f32::from(event.position.x);
        let store = self.store.clone();
        // The window listener lives until the next frame, so moves can still
        // arrive after the mouse-up that ended the drag.
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        match drag {
            Drag::Slider {
                field,
                start_x,
                start_value,
                width,
                fine,
            } => {
                let field = *field;
                if *fine != event.modifiers.alt {
                    *start_value = field_value(&store, field, cx);
                    *start_x = x;
                    *fine = event.modifiers.alt;
                }
                let (min, max) = field.range();
                let scale = if *fine { 0.1 } else { 1.0 };
                let value = *start_value + (x - *start_x) / *width * scale * (max - min);
                self.set_field(field, stepped(field, value), cx);
            }
            Drag::Scrub {
                field,
                start_x,
                start_value,
                scrubbing,
            } => {
                let field = *field;
                *scrubbing |= (x - *start_x).abs() > SCRUB_THRESHOLD;
                if !*scrubbing {
                    return;
                }
                let (min, max) = field.range();
                let scale =
                    if event.modifiers.shift { 0.0005 } else { 0.005 } * (max - min);
                let value = *start_value + (x - *start_x) * scale;
                self.set_field(field, stepped(field, value), cx);
            }
            Drag::Curve {
                kind,
                others,
                start,
                current,
                pointer,
                size,
            } => {
                let kind = *kind;
                let max_y = kind.range().max_y();
                let dx = f64::from(f32::from(event.position.x - pointer.x));
                let dy = f64::from(f32::from(event.position.y - pointer.y));
                let moved = ControlPoint {
                    x: start.x + dx * 255. / f64::from(f32::from(size.width)),
                    y: start.y - dy * max_y / f64::from(f32::from(size.height)),
                };
                *current = if is_endpoint_point(*start) {
                    ControlPoint {
                        x: start.x,
                        y: moved.y.clamp(0., max_y),
                    }
                } else {
                    normalize_interior_point(moved, kind.range())
                };
                let mut points = others.clone();
                points.push(*current);
                self.store.update(cx, |s, cx| s.set_curve(kind, points, cx));
            }
            Drag::Opacity {
                layer_idx,
                start_x,
                start_value,
                width,
            } => {
                let opacity = ((*start_value + (x - *start_x) / *width) * 100.)
                    .round()
                    .clamp(0., 100.)
                    / 100.;
                let layer_idx = *layer_idx;
                self.store
                    .update(cx, |s, cx| s.set_layer_opacity(layer_idx, opacity, cx));
            }
            Drag::Wheel {
                channel,
                start,
                angle,
                pointer,
                constrained,
            } => {
                let channel = *channel;
                *constrained = event.modifiers.shift;
                let g = WheelGeometry::new(WHEEL_SIZE);
                let mut point = g.point_at(
                    start.0 + f64::from(f32::from(event.position.x - pointer.x)),
                    start.1 + f64::from(f32::from(event.position.y - pointer.y)),
                );
                if *constrained {
                    point.angle = *angle;
                }
                self.store
                    .update(cx, |s, cx| s.set_hsl_wheel_point(channel, point, cx));
            }
            Drag::WheelPuck {
                zone,
                start,
                pointer,
                scale,
            } => {
                let zone = *zone;
                let d = event.position - *pointer;
                let x = start.0 + f32::from(d.x) / *scale;
                let y = start.1 + f32::from(d.y) / *scale;
                self.store
                    .update(cx, |s, cx| s.set_wheel_puck(zone, x, y, cx));
            }
        }
        self.store.update(cx, |s, cx| s.defer_final_preview(cx));
        cx.notify();
    }

    /// Start `drag`; its edits apply live and persist once at `drag_end`.
    pub fn start_drag(&mut self, drag: Drag, cx: &mut Context<Self>) {
        self.store.update(cx, |s, _| s.begin_live_edits());
        self.drag = Some(drag);
        cx.notify();
    }

    pub fn drag_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Drag::Scrub {
            field,
            scrubbing: false,
            ..
        }) = self.drag
        {
            self.start_editing(field, window, cx);
        }
        self.drag = None;
        self.store.update(cx, |s, _| s.end_live_edits());
        cx.notify();
    }

    pub fn field_value(&self, field: AdjustmentField, cx: &App) -> f32 {
        field_value(&self.store, field, cx)
    }

    pub fn set_field(&self, field: AdjustmentField, value: f32, cx: &mut App) {
        self.store
            .update(cx, |s, cx| s.set_adjustment(field, field.clamp(value), cx));
    }

    pub fn slider_down(
        &mut self,
        field: AdjustmentField,
        event: &MouseDownEvent,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        if event.click_count >= 2 {
            self.set_field(field, field.default_value(), cx);
            return;
        }
        self.start_drag(
            Drag::Slider {
                field,
                start_x: f32::from(event.position.x),
                start_value: self.field_value(field, cx),
                width: width.max(1.),
                fine: event.modifiers.alt,
            },
            cx,
        );
    }

    pub fn curve_down(
        &mut self,
        kind: CurveKind,
        event: &MouseDownEvent,
        bounds: gpui::Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((_, values)) = self.store.read(cx).adjustment_layer() else {
            return;
        };
        let mut points = kind.points(values);
        let hit = points.iter().position(|p| {
            let pos = curve_position(kind, *p, bounds);
            let d = pos - event.position;
            f32::from(d.x).hypot(f32::from(d.y)) <= CURVE_HIT_RADIUS
        });
        let start = match hit {
            Some(index) if event.click_count >= 2 => {
                if is_endpoint_point(points[index]) {
                    points[index].y = kind.endpoint_reset_y(points[index]);
                } else {
                    points.remove(index);
                }
                self.store.update(cx, |s, cx| s.set_curve(kind, points, cx));
                return;
            }
            Some(index) => points.remove(index),
            None => {
                self.store.update(cx, |s, _| s.begin_live_edits());
                let local = event.position - bounds.origin;
                let max_y = kind.range().max_y();
                let new = normalize_interior_point(
                    ControlPoint {
                        x: f64::from(local.x / bounds.size.width) * 255.,
                        y: max_y * (1. - f64::from(local.y / bounds.size.height)),
                    },
                    kind.range(),
                );
                let mut with_new = points.clone();
                with_new.push(new);
                self.store
                    .update(cx, |s, cx| s.set_curve(kind, with_new, cx));
                new
            }
        };
        self.start_drag(
            Drag::Curve {
                kind,
                others: points,
                start,
                current: start,
                pointer: event.position,
                size: bounds.size,
            },
            cx,
        );
    }

    pub fn wheel_down(
        &mut self,
        event: &MouseDownEvent,
        bounds: gpui::Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((_, values)) = self.store.read(cx).adjustment_layer() else {
            return;
        };
        let points = hsl_wheel_points(values);
        let g = WheelGeometry::new(WHEEL_SIZE);
        let local = event.position - bounds.origin;
        let (lx, ly) = (f64::from(f32::from(local.x)), f64::from(f32::from(local.y)));
        let hit = HslChannel::ALL.into_iter().find(|channel| {
            let pos = g.point_position(points[channel.index()]);
            (pos.x - lx).hypot(pos.y - ly) <= f64::from(WHEEL_HIT_RADIUS)
        });
        let Some(channel) = hit else {
            return;
        };
        if event.click_count >= 2 {
            self.store.update(cx, |s, cx| {
                s.set_hsl_wheel_point(
                    channel,
                    shade_canvas::scope::hsl_to_wheel_point(
                        shade_canvas::scope::HSL_WHEEL_BASE_ANGLES[channel.index()],
                        0.,
                        0.,
                    ),
                    cx,
                )
            });
            return;
        }
        let point = points[channel.index()];
        let pos = g.point_position(point);
        self.start_drag(
            Drag::Wheel {
                channel,
                start: (pos.x, pos.y),
                angle: point.angle,
                pointer: event.position,
                constrained: event.modifiers.shift,
            },
            cx,
        );
    }

    pub fn color_wheel_down(
        &mut self,
        zone: ColorZone,
        event: &MouseDownEvent,
        bounds: gpui::Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if event.click_count >= 2 {
            self.store
                .update(cx, |s, cx| s.set_wheel_puck(zone, 0., 0., cx));
            return;
        }
        let g = ColorWheelGeometry::new(bounds, COLOR_WHEEL_SIZE);
        let start = (
            self.field_value(AdjustmentField::WheelX(zone), cx),
            self.field_value(AdjustmentField::WheelY(zone), cx),
        );
        self.start_drag(
            Drag::WheelPuck {
                zone,
                start,
                pointer: event.position,
                scale: g.puck_scale(),
            },
            cx,
        );
    }

    // ── Typed values ─────────────────────────────────────────────────────

    pub fn start_editing(
        &mut self,
        field: AdjustmentField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = format!("{}", self.field_value(field, cx));
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, move |this, _, event, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_editing(cx);
                }
            });
        self.editing = Some((field, input, subscription));
    }

    pub fn commit_editing(&mut self, cx: &mut Context<Self>) {
        let Some((field, input, _)) = self.editing.take() else {
            return;
        };
        if let Ok(value) = input.read(cx).value().trim().parse::<f32>() {
            if value.is_finite() {
                self.set_field(field, value, cx);
            }
        }
        cx.notify();
    }
}

/// Current value of `field` on the inspected adjustment layer.
pub fn field_value(store: &Entity<Store>, field: AdjustmentField, cx: &App) -> f32 {
    store
        .read(cx)
        .adjustment_layer()
        .map_or(field.default_value(), |(_, values)| field.value(values))
}

/// `value` rounded to the field's step grid.
pub fn stepped(field: AdjustmentField, value: f32) -> f32 {
    let (min, _) = field.range();
    let step = field.step();
    field.clamp(((value - min) / step).round() * step + min)
}

// ── Rendering ───────────────────────────────────────────────────────────────

impl Render for Inspector {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        for image in self.dropped.drain(..) {
            window
                .drop_image(image)
                .expect("failed to drop scope image from atlas");
        }
        let style = *cx.global::<Style>();
        let entity = cx.entity();
        let state = self.store.read(cx);
        let layer = state.inspected_layer().map(|idx| {
            &state
                .stack
                .as_ref()
                .expect("inspected layer implies a stack")
                .layers[idx]
        });

        let body: Vec<AnyElement> = match layer {
            Some(layer) if layer.kind == "adjustment" => {
                let values = layer
                    .adjustments
                    .as_ref()
                    .expect("adjustment layer has values");
                self.adjustment_sections(values, state, style, &entity)
            }
            Some(layer) if layer.kind == "text" => vec![self.section(
                "Text",
                style,
                &entity,
                vec![self.text_editor.clone().into_any_element()],
            )],
            Some(layer) if layer.kind == "group" => Vec::new(),
            Some(_) => self.image_sections(state, style, &entity),
            None => Vec::new(),
        };
        let opacity = self.opacity_row(state, style, &entity);

        let drag_listener = self.drag.is_some().then(|| {
            let entity = entity.clone();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moved = entity.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            moved.update(cx, |this, cx| this.drag_move(event, cx));
                        }
                    });
                    let ended = entity.clone();
                    window.on_mouse_event(
                        move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble
                                && event.button == MouseButton::Left
                            {
                                ended.update(cx, |this, cx| this.drag_end(window, cx));
                            }
                        },
                    );
                },
            )
            .absolute()
            .size_0()
        });

        let tab_segment = |id, label, tab| {
            let target = entity.clone();
            Segment {
                id,
                label,
                selected: self.tab == tab,
                enabled: true,
                on_click: Box::new(move |cx| {
                    target.update(cx, |this, cx| {
                        this.tab = tab;
                        cx.notify();
                    })
                }),
            }
        };
        let tabs = div()
            .flex_none()
            .px(spacing::XS4)
            .py(spacing::XS5)
            .border_b_1()
            .border_color(style.panel_border)
            .child(
                segmented(
                    &style,
                    px(22.),
                    [
                        tab_segment("inspector-tab-edit", "Edit", InspectorTab::Edit),
                        tab_segment(
                            "inspector-tab-presets",
                            "Presets",
                            InspectorTab::Presets,
                        ),
                    ],
                )
                .w_full()
                .text_size(FONT_SIZE_SM),
            );

        // A floating panel on the right of the viewport. Edit: the layers stay put
        // above the layer's scrolling sections. Presets: the presets panel scrolls.
        let content: Vec<AnyElement> = match self.tab {
            InspectorTab::Edit => vec![
                // The border stays on the outside: inside the scroll area it
                // would scroll away with the layers.
                div()
                    .flex_none()
                    .border_b_1()
                    .border_color(style.panel_border)
                    .child(
                        div()
                            .id("inspector-layers")
                            .max_h(px(280.))
                            .overflow_y_scrollbar()
                            .p(spacing::XS4)
                            .child(self.layers_panel.clone().into_any_element()),
                    )
                    .into_any_element(),
                div()
                    .id("inspector-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(v_flex().children(opacity).children(body))
                    .into_any_element(),
            ],
            InspectorTab::Presets => vec![div()
                .id("inspector-presets")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p(spacing::XS4)
                .child(self.presets_panel.clone().into_any_element())
                .into_any_element()],
        };
        div()
            .h_full()
            .flex_shrink_0()
            .p(PANEL_INSET)
            .pl(px(0.))
            .children(drag_listener)
            .child(
                v_flex()
                    // Floats over the viewport; presses stay with the panel.
                    .occlude()
                    .w(INSPECTOR_WIDTH)
                    .h_full()
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(style.panel_border)
                    .bg(style.panel)
                    .shadow_lg()
                    .overflow_hidden()
                    .child(tabs)
                    .children(content),
            )
    }
}

impl Inspector {
    /// Opacity of the selected (non-image) layer, atop the scrolling sections.
    pub fn opacity_row(
        &self,
        state: &Store,
        style: Style,
        entity: &Entity<Self>,
    ) -> Option<AnyElement> {
        let layer_idx = state.selected_layer?;
        let layer = state
            .layer_info(layer_idx)
            .filter(|layer| layer.kind != "image" && layer.kind != "group")?;
        let opacity = layer.opacity;
        let down = entity.clone();
        Some(
            div()
                .px(spacing::XS4)
                .pt(spacing::XS4)
                .child(slider_bar(
                    "layer-opacity",
                    SliderBar {
                        fraction: opacity,
                        accent: None,
                        dragging: matches!(self.drag, Some(Drag::Opacity { .. })),
                    },
                    div().child("Opacity").into_any_element(),
                    div()
                        .child(format!("{}%", (opacity * 100.0).round()))
                        .into_any_element(),
                    style,
                    Box::new(move |event, bounds, _, cx| {
                        let width = f32::from(bounds.size.width).max(1.);
                        down.update(cx, |this, cx| {
                            this.start_drag(
                                Drag::Opacity {
                                    layer_idx,
                                    start_x: f32::from(event.position.x),
                                    start_value: opacity,
                                    width,
                                },
                                cx,
                            )
                        });
                    }),
                ))
                .into_any_element(),
        )
    }

    pub fn adjustment_sections(
        &self,
        values: &AdjustmentValues,
        state: &Store,
        style: Style,
        entity: &Entity<Self>,
    ) -> Vec<AnyElement> {
        use AdjustmentField::*;
        let row = |field| self.slider_row(field, values, None, style, entity);
        let histogram = self.scopes.as_ref().map(|s| s.histogram.clone());
        let picker_active = state.white_balance_picker.is_some()
            && state.white_balance_picker == state.adjustment_layer().map(|(i, _)| i);
        let store = self.store.clone();
        let picker = div()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new("wb-picker")
                    .ghost()
                    .small()
                    .icon(Icon::default().data(ICON_PICKER))
                    .selected(picker_active)
                    .tooltip(if picker_active {
                        "Cancel white balance picker"
                    } else {
                        "Pick neutral white balance"
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        store.update(cx, |s, cx| s.toggle_white_balance_picker(cx))
                    }),
            );
        vec![
            self.section(
                "Light",
                style,
                entity,
                vec![
                    row(Exposure),
                    row(Gamma),
                    row(Contrast),
                    self.curve_row(
                        CurveKind::Tone,
                        values,
                        histogram.clone(),
                        state.tone_sample,
                        style,
                        entity,
                    ),
                    row(Blacks),
                    row(Whites),
                ],
            ),
            self.section_with_action(
                "Color",
                Some(picker.into_any_element()),
                style,
                entity,
                vec![
                    row(Temperature),
                    row(Tint),
                    row(Saturation),
                    row(Vibrancy),
                    self.curve_row(CurveKind::Ls, values, histogram, None, style, entity),
                ],
            ),
            self.section(
                "Color Wheels",
                style,
                entity,
                ColorZone::ALL
                    .into_iter()
                    .map(|zone| self.color_wheel_row(zone, values, style, entity))
                    .collect(),
            ),
            self.section(
                "HSL",
                style,
                entity,
                vec![self.hsl_section(values, style, entity)],
            ),
            self.section(
                "Effects",
                style,
                entity,
                vec![
                    row(Glow),
                    row(Vignette),
                    row(Sharpen),
                    row(Grain),
                    row(GrainSize),
                ],
            ),
            self.section(
                "Denoise",
                style,
                entity,
                vec![row(DenoiseLuma), row(DenoiseChroma)],
            ),
        ]
    }

    /// Bar slider with the label inside on the left and the scrubbable
    /// value on the right; dragging the bar moves the value relatively.
    pub fn slider_row(
        &self,
        field: AdjustmentField,
        values: &AdjustmentValues,
        accent: Option<Hsla>,
        style: Style,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let value = field.value(values);
        let (min, max) = field.range();
        let fraction = ((value - min) / (max - min)).clamp(0., 1.);
        let dragging =
            matches!(self.drag, Some(Drag::Slider { field: f, .. }) if f == field);
        let value_label = match &self.editing {
            Some((editing, input, _)) if *editing == field => {
                Input::new(input).xsmall().w(px(64.)).into_any_element()
            }
            _ => {
                let scrub = entity.clone();
                div()
                    .id(SharedString::from(format!("value-{field:?}")))
                    .cursor_ew_resize()
                    .child(field.format(value))
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                        cx.stop_propagation();
                        scrub.update(cx, |this, cx| {
                            this.start_drag(
                                Drag::Scrub {
                                    field,
                                    start_x: f32::from(event.position.x),
                                    start_value: this.field_value(field, cx),
                                    scrubbing: false,
                                },
                                cx,
                            );
                        });
                    })
                    .into_any_element()
            }
        };
        let down = entity.clone();
        slider_bar(
            format!("slider-{field:?}"),
            SliderBar {
                fraction,
                accent,
                dragging,
            },
            div().child(field.label()).into_any_element(),
            value_label,
            style,
            Box::new(move |event, bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                down.update(cx, |this, cx| this.slider_down(field, event, width, cx));
            }),
        )
        .into_any_element()
    }

    pub fn curve_row(
        &self,
        kind: CurveKind,
        values: &AdjustmentValues,
        histogram: Option<shade_canvas::curve::LuminanceHistogram>,
        tone_sample: Option<f64>,
        style: Style,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let dragging = match &self.drag {
            Some(Drag::Curve {
                kind: k, current, ..
            }) if *k == kind => Some(*current),
            _ => None,
        };
        let down = entity.clone();
        let labels = (kind == CurveKind::Ls).then(|| {
            h_flex()
                .justify_between()
                .px(spacing::XS5)
                .mt(spacing::XS5)
                .text_size(px(11.))
                .text_color(style.text_faint)
                .child("Lum")
                .child("Sat")
        });
        v_flex()
            .pt(spacing::XS4)
            .gap(px(6.))
            .child(
                div()
                    .pl(px(10.))
                    .text_size(FONT_SIZE_SM)
                    .text_color(style.text_muted)
                    .child(kind.label()),
            )
            .child(
                v_flex()
                    .rounded(radius::SM)
                    .overflow_hidden()
                    .child(
                        curve_editor(
                            CurveView {
                                kind,
                                points: kind.points(values),
                                histogram,
                                tone_sample,
                                dragging,
                            },
                            style,
                            Box::new(move |event, bounds, _, cx| {
                                down.update(cx, |this, cx| {
                                    this.curve_down(kind, event, bounds, cx)
                                });
                            }),
                        )
                        .w_full()
                        .h(if kind == CurveKind::Tone {
                            TONE_CURVE_SIZE
                        } else {
                            CURVE_HEIGHT
                        }),
                    )
                    .children(labels),
            )
            .into_any_element()
    }

    /// `zone`'s color wheel: title with a reset button, the wheel, and its
    /// Exp / Sat sliders below.
    pub fn color_wheel_row(
        &self,
        zone: ColorZone,
        values: &AdjustmentValues,
        style: Style,
        entity: &Entity<Self>,
    ) -> AnyElement {
        use AdjustmentField::{WheelExposure, WheelSaturation, WheelX, WheelY};
        let store = self.store.clone();
        let reset = Button::new(SharedString::from(format!("reset-{zone:?}")))
            .ghost()
            .xsmall()
            .icon(Icon::default().data(ICON_RESET))
            .tooltip(format!("Reset {}", zone.label().to_lowercase()))
            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.reset_wheel(zone, cx)));
        let down = entity.clone();
        let wheel = color_wheel(
            ColorWheelView {
                image: color_wheel_image(),
                disk_size: COLOR_WHEEL_SIZE,
                puck: (WheelX(zone).value(values), WheelY(zone).value(values)),
            },
            style,
            Box::new(move |event, bounds, _, cx| {
                down.update(cx, |this, cx| {
                    this.color_wheel_down(zone, event, bounds, cx)
                });
            }),
        )
        .size(px(COLOR_WHEEL_SIZE as f32));
        v_flex()
            .pt(spacing::XS4)
            .gap(px(6.))
            .child(
                h_flex()
                    .relative()
                    .h(px(24.))
                    .justify_center()
                    .text_size(FONT_SIZE_SM)
                    .text_color(style.text_muted)
                    .child(zone.label())
                    .child(div().absolute().right_0().child(reset)),
            )
            .child(h_flex().justify_center().child(wheel))
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(div().flex_1().child(self.slider_row(
                        WheelExposure(zone),
                        values,
                        None,
                        style,
                        entity,
                    )))
                    .child(div().flex_1().child(self.slider_row(
                        WheelSaturation(zone),
                        values,
                        None,
                        style,
                        entity,
                    ))),
            )
            .into_any_element()
    }

    pub fn hsl_section(
        &self,
        values: &AdjustmentValues,
        style: Style,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let channel = self.hsl_channel;
        let accent = c(channel.accent());
        let toggle = entity.clone();
        let tabs = h_flex()
            .flex_1()
            .h(px(28.))
            .p(px(2.))
            .gap(px(2.))
            .rounded(px(8.))
            .bg(style.surface)
            .children(HslChannel::ALL.map(|tab| {
                let select = entity.clone();
                let active = tab == channel;
                div()
                    .id(tab.label())
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(active, |d| {
                        d.bg(c(tab.accent()).opacity(0.15))
                            .text_color(c(tab.accent()))
                    })
                    .when(!active, |d| {
                        d.text_color(style.text_muted)
                            .hover(|d| d.text_color(style.text))
                    })
                    .child(tab.label().to_uppercase())
                    .on_click(move |_, _, cx| {
                        select.update(cx, |this, cx| {
                            this.hsl_channel = tab;
                            cx.notify();
                        })
                    })
            }));
        let header = h_flex().gap(spacing::XS4).child(tabs).child(
            Button::new("hsl-scope")
                .icon(Icon::default().data(ICON_VECTORSCOPE))
                .small()
                .selected(self.hsl_scope)
                .tooltip(if self.hsl_scope {
                    "Show HSL sliders"
                } else {
                    "Show vectorscope"
                })
                .on_click(move |_, window, cx| {
                    toggle.update(cx, |this, cx| {
                        this.hsl_scope = !this.hsl_scope;
                        let store = this.store.clone();
                        this.sync(&store, window, cx);
                        cx.notify();
                    })
                }),
        );
        let middle = if self.hsl_scope {
            div()
                .flex()
                .justify_center()
                .py(spacing::XS4)
                .child(self.wheel(values, style, entity))
                .into_any_element()
        } else {
            v_flex()
                .gap(px(3.))
                .child(self.slider_row(
                    AdjustmentField::HslHue(channel),
                    values,
                    Some(accent),
                    style,
                    entity,
                ))
                .child(self.slider_row(
                    AdjustmentField::HslSat(channel),
                    values,
                    Some(accent),
                    style,
                    entity,
                ))
                .into_any_element()
        };
        v_flex()
            .gap(px(3.))
            .child(div().pb(spacing::XS5).child(header))
            .child(middle)
            .child(self.slider_row(
                AdjustmentField::HslLum(channel),
                values,
                Some(accent),
                style,
                entity,
            ))
            .into_any_element()
    }

    pub fn wheel(
        &self,
        values: &AdjustmentValues,
        style: Style,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let g = WheelGeometry::new(WHEEL_SIZE);
        let constrained = match &self.drag {
            Some(Drag::Wheel {
                channel,
                constrained: true,
                ..
            }) => Some(channel.index()),
            _ => None,
        };
        let down = entity.clone();
        let labels = SCOPE_TARGETS.iter().map(|(label, color, rgb)| {
            let v = rgb_to_scope_vector(rgb[0], rgb[1], rgb[2]);
            let (x, y) = (
                g.center + v.x * g.scope_radius,
                g.center + v.y * g.scope_radius,
            );
            div()
                .absolute()
                .left(px(x as f32 - 10.))
                .top(px(y as f32 - 22.))
                .w(px(20.))
                .flex()
                .justify_center()
                .text_size(px(10.))
                .text_color(c(*color).opacity(0.72))
                .child(*label)
        });
        div()
            .relative()
            .size(px(WHEEL_SIZE as f32))
            .child(
                hsl_wheel(
                    WheelView {
                        points: hsl_wheel_points(values),
                        colors: HslChannel::ALL.map(|ch| c(ch.accent())),
                        active: self.hsl_channel.index(),
                        image: self.scopes.as_ref().and_then(|s| s.wheel.clone()),
                        constrained,
                    },
                    style,
                    Box::new(move |event, bounds, _, cx| {
                        down.update(cx, |this, cx| this.wheel_down(event, bounds, cx));
                    }),
                )
                .size_full(),
            )
            .children(labels)
            .into_any_element()
    }

    /// Image layer: artboard background and image details.
    pub fn image_sections(
        &self,
        state: &Store,
        style: Style,
        entity: &Entity<Self>,
    ) -> Vec<AnyElement> {
        let stack = state.stack.as_ref().expect("image layer implies a stack");
        let transparent = stack.background_color.is_none();
        let store = self.store.clone();
        let background = self.background.clone();
        let artboard = v_flex()
            .gap(px(6.))
            .child(self.frame_panel.clone())
            .child(group_label("Background", &style))
            .child(
                field_box(&style)
                    .gap(spacing::XS4)
                    .child(ColorPicker::new(&self.background))
                    .child(
                        Checkbox::new("transparent-bg")
                            .label("Transparent")
                            .small()
                            .checked(transparent)
                            .on_click(move |checked, _, cx| {
                                let color = (!checked).then(|| {
                                    background.read(cx).value().map_or([1.0; 4], |c| {
                                        let rgba = c.to_rgb();
                                        [rgba.r, rgba.g, rgba.b, 1.0]
                                    })
                                });
                                store.update(cx, |s, cx| s.set_background(color, cx));
                            }),
                    ),
            );
        let details =
            v_flex()
                .gap(px(2.))
                .children(state.image_details().into_iter().map(|(label, value)| {
                    h_flex()
                        .items_start()
                        .gap(spacing::XS4)
                        .py(px(3.))
                        .text_size(FONT_SIZE_SM)
                        .child(
                            div()
                                .w(px(76.))
                                .flex_none()
                                .whitespace_nowrap()
                                .text_color(style.text_faint)
                                .child(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(style.text_strong)
                                .child(value),
                        )
                }));
        vec![
            self.section("Artboard", style, entity, vec![artboard.into_any_element()]),
            self.section("Image", style, entity, vec![details.into_any_element()]),
        ]
    }
}

pub fn section_header(title: &'static str, style: Style) -> impl IntoElement {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(style.text)
        .child(title)
}

impl Inspector {
    /// Foldable section: disclosure header, then its controls; sections are
    /// separated by a rule.
    pub fn section(
        &self,
        title: &'static str,
        style: Style,
        entity: &Entity<Self>,
        children: Vec<AnyElement>,
    ) -> AnyElement {
        self.section_with_action(title, None, style, entity, children)
    }

    /// `section` with a control at the right end of its header.
    pub fn section_with_action(
        &self,
        title: &'static str,
        action: Option<AnyElement>,
        style: Style,
        entity: &Entity<Self>,
        children: Vec<AnyElement>,
    ) -> AnyElement {
        let open = !self.collapsed.contains(&title);
        let toggle = entity.clone();
        v_flex()
            .px(spacing::XS4)
            .py(spacing::XS5)
            .border_b_1()
            .border_color(style.panel_border)
            .child(
                h_flex()
                    .id(title)
                    .h(px(28.))
                    .gap(spacing::XS4)
                    .cursor_pointer()
                    .child(
                        Icon::new(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall()
                        .text_color(style.text_faint),
                    )
                    .child(div().flex_1().child(section_header(title, style)))
                    .children(action)
                    .on_click(move |_, _, cx| {
                        toggle.update(cx, |this, cx| {
                            match this.collapsed.iter().position(|t| *t == title) {
                                Some(index) => {
                                    this.collapsed.remove(index);
                                }
                                None => this.collapsed.push(title),
                            }
                            cx.notify();
                        })
                    }),
            )
            .when(open, |section| {
                section.child(
                    v_flex()
                        .pt(px(2.))
                        .pb(spacing::XS5)
                        .gap(px(3.))
                        .children(children),
                )
            })
            .into_any_element()
    }
}
