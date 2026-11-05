//! Canvas overlays of the layer tools: gradient mask handles, brush painting,
//! on-canvas text editing and the text quick controls.
//!
//! Interface (for the viewport's overlay hook): [`Overlays`] is one view,
//! mounted as an absolutely positioned, full-size child of the editor canvas
//! element. It reads the camera through `Store::world_transform` (viewport
//! local pixels, i.e. relative to the canvas element) and the active tool from
//! `Store::layer_tools.tool`. It consumes left-button presses it acts on
//! (`stop_propagation`) and lets everything else (scroll, pinch, presses it
//! ignores) through to the canvas. Outputs are paint calls and `Store`
//! methods from `layer_tools.rs`.

pub mod brush;
pub mod gradient_mask;
pub mod text;

use gpui::{
    canvas, div, prelude::*, Bounds, Context, Entity, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Subscription, Window,
};
use gpui_component::input::{InputEvent, TextareaState};
use gpui_component::slider::{SliderEvent, SliderState};
use shade_canvas::types::Point;

use crate::layer_tools::{LayerTool, BRUSH_RADIUS_RANGE};
use crate::store::Store;
use crate::views::editor::point;
use crate::views::text_style::{TextStyleEditor, TextStyleLayout};

pub struct Overlays {
    pub store: Entity<Store>,
    pub text: Entity<TextareaState>,
    pub quick: Entity<TextStyleEditor>,
    pub brush_radius: Entity<SliderState>,
    pub brush_softness: Entity<SliderState>,
    /// `LayerTools::text_edit_session` the text field was last loaded for.
    pub text_session: u64,
    pub _subscriptions: Vec<Subscription>,
}

impl Overlays {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx));
        let quick = cx.new(|cx| TextStyleEditor::new(store.clone(), TextStyleLayout::Quick, window, cx));
        let brush = &store.read(cx).layer_tools.brush;
        let (radius, softness) = (brush.radius, brush.softness);
        let brush_radius = cx.new(|_| {
            SliderState::new()
                .min(BRUSH_RADIUS_RANGE.0)
                .max(BRUSH_RADIUS_RANGE.1)
                .step(1.)
                .default_value(radius)
        });
        let brush_softness =
            cx.new(|_| SliderState::new().min(0.).max(1.).step(0.01).default_value(softness));
        let mut subscriptions = Vec::new();
        let target = store.clone();
        subscriptions.push(cx.subscribe(&brush_radius, move |_, _, event, cx| {
            let SliderEvent::Change(value) = event else {
                return;
            };
            let value = value.start();
            target.update(cx, |s, cx| {
                s.layer_tools.brush.radius = value;
                cx.notify();
            });
        }));
        let target = store.clone();
        subscriptions.push(cx.subscribe(&brush_softness, move |_, _, event, cx| {
            let SliderEvent::Change(value) = event else {
                return;
            };
            let value = value.start();
            target.update(cx, |s, cx| {
                s.layer_tools.brush.softness = value;
                cx.notify();
            });
        }));
        subscriptions.push(cx.subscribe(&text, |this: &mut Self, text, event, cx| {
            let editing = this.store.read(cx).layer_tools.editing_text;
            let Some(idx) = editing else {
                return;
            };
            match event {
                InputEvent::Change => {
                    let content = text.read(cx).value().to_string();
                    this.store.update(cx, |s, cx| s.set_text_content(idx, content, cx));
                }
                InputEvent::Blur => this.store.update(cx, |s, cx| s.finish_text_editing(cx)),
                InputEvent::PressEnter { .. } | InputEvent::Focus => {}
            }
        }));
        subscriptions.push(cx.observe_in(&store, window, |this: &mut Self, store, window, cx| {
            store.update(cx, |s, cx| s.sync_mask_overlay(cx));
            this.load_text_session(window, cx);
            cx.notify();
        }));
        Self {
            store,
            text,
            quick,
            brush_radius,
            brush_softness,
            text_session: 0,
            _subscriptions: subscriptions,
        }
    }

    /// Load and focus the text field when a new editing session started.
    pub fn load_text_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.store.read(cx);
        let session = state.layer_tools.text_edit_session;
        let Some(idx) = state.layer_tools.editing_text else {
            return;
        };
        // A just-created layer may not be in the stack yet; retry on the next update.
        let Some(content) = state.text_layer(idx).map(|t| t.content.clone()) else {
            return;
        };
        if session == self.text_session {
            return;
        }
        self.text_session = session;
        self.text.update(cx, |t, cx| {
            t.set_value(content, window, cx);
            t.focus(window, cx);
            t.select_all(window, cx);
        });
    }
}

/// Left press on the canvas. Returns whether a layer tool took it.
pub fn mouse_down(store: &mut Store, local: Point, alt: bool, clicks: usize, cx: &mut Context<Store>) -> bool {
    if store.world_transform().is_none() {
        return false;
    }
    if let Some(editing) = store.layer_tools.editing_text {
        if store.text_layer_at(local) != Some(editing) {
            store.finish_text_editing(cx);
        }
    }
    if store.layer_tools.tool == LayerTool::Text {
        store.text_tool_click(local, cx);
        return true;
    }
    if store.brush_active() {
        let erase = alt != store.layer_tools.brush.erase;
        store.begin_stroke(local, erase, cx);
        return true;
    }
    if let Some(handle) = store.gradient_handle_at(local) {
        let (layer_idx, origin) = store.active_gradient().expect("a handle implies a gradient");
        store.layer_tools.gradient_drag = Some(crate::layer_tools::GradientDrag {
            layer_idx,
            handle,
            start: local,
            origin,
        });
        return true;
    }
    if clicks >= 2 {
        if let Some(idx) = store.text_layer_at(local) {
            store.start_text_editing(idx, cx);
            return true;
        }
    }
    false
}

pub fn mouse_move(store: &mut Store, local: Point, inside: bool, cx: &mut Context<Store>) {
    if store.layer_tools.stroke.is_some() {
        store.layer_tools.hover = Some(local);
        store.extend_stroke(local, cx);
    } else if store.layer_tools.gradient_drag.is_some() {
        store.drag_gradient(local, cx);
    } else if store.brush_active() {
        store.layer_tools.hover = inside.then_some(local);
        cx.notify();
    } else if store.layer_tools.hover.take().is_some() {
        cx.notify();
    }
}

pub fn mouse_up(store: &mut Store, cx: &mut Context<Store>) {
    store.end_stroke(cx);
    store.end_gradient_drag(cx);
}

impl Render for Overlays {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.clone();
        let state = store.read(cx);
        let down_store = store.clone();
        let paint_store = store.clone();
        div()
            .id("layer-tool-overlays")
            .absolute()
            .size_full()
            .when(state.brush_active(), |d| d.cursor(gpui::CursorStyle::Crosshair))
            .when(state.layer_tools.tool == LayerTool::Text, |d| d.cursor_text())
            .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
                let consumed = down_store.update(cx, |s, cx| {
                    let local = s.local(point(event.position));
                    mouse_down(s, local, event.modifiers.alt, event.click_count, cx)
                });
                if consumed {
                    cx.stop_propagation();
                }
            })
            .children(brush::mask_overlay(state))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds: Bounds<Pixels>, _, window, cx| {
                        let move_store = paint_store.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase != gpui::DispatchPhase::Bubble {
                                return;
                            }
                            let inside = bounds.contains(&event.position);
                            move_store.update(cx, |s, cx| {
                                let local = s.local(point(event.position));
                                mouse_move(s, local, inside, cx)
                            });
                        });
                        let up_store = paint_store.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == gpui::DispatchPhase::Bubble && event.button == MouseButton::Left {
                                up_store.update(cx, mouse_up);
                            }
                        });
                        let state = paint_store.read(cx);
                        let Some(transform) = state.world_transform() else {
                            return;
                        };
                        let origin = bounds.origin;
                        brush::paint_strokes(state, transform, origin, window);
                        gradient_mask::paint(state, transform, origin, window);
                        brush::paint_cursor(state, transform, origin, window);
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(text::editor(state, &self.text))
            .children(text::quick_controls(state, &self.quick))
            .children(brush::controls(state, &store, &self.brush_radius, &self.brush_softness, cx))
            .children(gradient_mask::controls(state, &store, cx))
            // TEMPORARY tool palette until the viewport's toolbar owns tool modes.
            .child(tool_palette(state, &store, cx))
    }
}

/// TEMPORARY: bottom-center tool buttons (shade-ui Viewport.tsx tool bar).
pub fn tool_palette(state: &Store, store: &Entity<Store>, cx: &gpui::App) -> impl IntoElement {
    use gpui_component::button::{Button, ButtonVariants};
    use gpui_component::{h_flex, Sizable};
    let style = cx.global::<crate::theme::Style>();
    let tools = [
        (LayerTool::Select, "Select"),
        (LayerTool::Brush, "Brush"),
        (LayerTool::Gradient, "Gradient"),
        (LayerTool::Text, "Text"),
    ];
    let active = state.layer_tools.tool;
    div().absolute().bottom_4().left_0().right_0().flex().justify_center().child(
        h_flex()
            .occlude()
            .gap_1()
            .p_1()
            .rounded_lg()
            .bg(style.surface_header.opacity(0.9))
            .children(tools.into_iter().map(|(tool, label)| {
                let store = store.clone();
                Button::new(label)
                    .small()
                    .label(label)
                    .map(|b| if tool == active { b.primary() } else { b.ghost() })
                    .on_click(move |_, _, cx| store.update(cx, |s, cx| s.set_layer_tool(tool, cx)))
            })),
    )
}

/// Convert a viewport-local point to window pixels.
pub fn to_window(local: Point, origin: gpui::Point<Pixels>) -> gpui::Point<Pixels> {
    gpui::point(
        origin.x + gpui::px(local.x as f32),
        origin.y + gpui::px(local.y as f32),
    )
}
