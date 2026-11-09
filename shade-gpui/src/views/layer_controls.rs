//! Floating viewport controls of the layer tools that own input state: the
//! on-canvas text field and text quick controls (anchored to the text layer
//! with `overlays::anchor`), and the brush size / softness / erase pill.
//! Pointer handling and painting are the overlays in `crate::overlays`.

use gpui::{div, hsla, prelude::*, px, App, Context, Div, Entity, MouseButton, Subscription, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{h_flex, Sizable};
use shade_canvas::types::Point;

use crate::layer_tools::BRUSH_RADIUS_RANGE;
use crate::overlays::anchor::{anchor, Placement};
use crate::overlays::OverlayView;
use crate::store::Store;
use crate::theme::{radius, spacing, Style};
use crate::views::text_style::{TextStyleEditor, TextStyleLayout};

/// Gap between the text bounds and the quick controls.
pub const QUICK_CONTROLS_GAP: f64 = 12.0;

pub struct LayerControls {
    pub store: Entity<Store>,
    pub text: Entity<TextareaState>,
    pub quick: Entity<TextStyleEditor>,
    pub brush_radius: Entity<SliderState>,
    pub brush_softness: Entity<SliderState>,
    /// `LayerTools::text_edit_session` the text field was last loaded for.
    pub text_session: u64,
    pub _subscriptions: Vec<Subscription>,
}

impl LayerControls {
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
        let brush_softness = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.01).default_value(softness));
        let target = store.clone();
        let radius_sub = cx.subscribe(&brush_radius, move |_, _, event, cx| {
            let SliderEvent::Change(value) = event else {
                return;
            };
            let value = value.start();
            target.update(cx, |s, cx| {
                s.layer_tools.brush.radius = value;
                cx.notify();
            });
        });
        let target = store.clone();
        let softness_sub = cx.subscribe(&brush_softness, move |_, _, event, cx| {
            let SliderEvent::Change(value) = event else {
                return;
            };
            let value = value.start();
            target.update(cx, |s, cx| {
                s.layer_tools.brush.softness = value;
                cx.notify();
            });
        });
        let text_sub = cx.subscribe(&text, |this: &mut Self, text, event, cx| {
            let Some(idx) = this.store.read(cx).layer_tools.editing_text else {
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
        });
        let store_sub = cx.observe_in(&store, window, |this: &mut Self, store, window, cx| {
            store.update(cx, |s, cx| s.sync_mask_overlay(cx));
            this.load_text_session(window, cx);
            cx.notify();
        });
        Self {
            store,
            text,
            quick,
            brush_radius,
            brush_softness,
            text_session: 0,
            _subscriptions: vec![radius_sub, softness_sub, text_sub, store_sub],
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

    /// Text field over the layer being edited. The rendered layer shows the
    /// result live; the field draws caret and selection only.
    pub fn text_field(&self, state: &Store, view: &OverlayView) -> Option<impl IntoElement> {
        let idx = state.layer_tools.editing_text?;
        let rect = view.rect_to_screen(state.text_bounds(idx)?);
        let layer = state.text_layer(idx)?;
        let font_size = (f64::from(layer.style.size_px) * view.transform.scale).max(1.0);
        let line_height = font_size * f64::from(layer.style.line_height);
        let family = state
            .layer_tools
            .fonts
            .iter()
            .find(|f| f.font_id == layer.style.font_id)
            .map(|f| gpui::SharedString::from(f.family.clone()));
        let weight = gpui::FontWeight(f32::from(layer.style.weight));
        let italic = layer.style.italic;
        let store = self.store.clone();
        Some(
            div()
                .absolute()
                .left(px(rect.x as f32))
                .top(px(rect.y as f32))
                .w(px(rect.width.max(24.0) as f32))
                .h(px(rect.height.max(font_size) as f32))
                .block_mouse_except_scroll()
                .rounded(radius::XS5)
                .border_1()
                .border_color(hsla(0.55, 0.9, 0.6, 0.8))
                .text_size(px(font_size as f32))
                .line_height(px(line_height as f32))
                .when_some(family, |field, family| field.font_family(family))
                .font_weight(weight)
                .when(italic, |field| field.italic())
                .text_color(gpui::transparent_black())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(move |event, _, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        store.update(cx, |s, cx| s.finish_text_editing(cx));
                    }
                })
                .child(
                    // The input sets its own size and a fixed line height; both must
                    // match the rendered layer for caret and selection to line up.
                    Textarea::new(&self.text)
                        .appearance(false)
                        .h_full()
                        .p_0()
                        .text_size(px(font_size as f32))
                        .line_height(px(line_height as f32))
                        .text_color(gpui::transparent_black()),
                ),
        )
    }

    /// Quick controls under the selected text layer's bounds.
    pub fn quick_controls(&self, state: &Store, view: &OverlayView) -> Option<gpui::AnyElement> {
        let (idx, _) = state.selected_text_layer()?;
        let controls = div()
            .block_mouse_except_scroll()
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(hsla(0., 0., 1., 0.12))
            .bg(gpui::rgba(0x18181cf0))
            .text_color(gpui::white())
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.quick.clone());
        let offset = Point { x: 0.0, y: QUICK_CONTROLS_GAP };
        Some(anchor(view, state.text_bounds(idx)?, Placement::BOTTOM, offset, controls))
    }

    pub fn brush_controls(&self, state: &Store, cx: &App) -> Option<impl IntoElement> {
        if !state.brush_active() {
            return None;
        }
        let brush = &state.layer_tools.brush;
        let erase = brush.erase;
        let separator = || div().h(px(14.)).w(px(1.)).bg(hsla(0., 0., 1., 0.2));
        let labeled = |label: &'static str, value: String, slider: &Entity<SliderState>| {
            h_flex()
                .gap(spacing::XS5)
                .child(label)
                .child(div().w(px(150.)).child(Slider::new(slider)))
                .child(div().w(px(40.)).child(value))
        };
        let store = self.store.clone();
        Some(
            pill(cx)
                .child("Mask")
                .child(div().text_color(hsla(0., 0., 1., 0.35)).child("Brush"))
                .child(separator())
                .child(labeled("Size", format!("{}px", brush.radius.round()), &self.brush_radius))
                .child(separator())
                .child(labeled("Softness", format!("{}%", (brush.softness * 100.).round()), &self.brush_softness))
                .child(separator())
                .child(
                    Button::new("brush-erase")
                        .xsmall()
                        .label("Erase")
                        .tooltip("Erase (or hold Option while painting)")
                        .map(|b| if erase { b.primary() } else { b.ghost() })
                        .on_click(move |_, _, cx| {
                            store.update(cx, |s, cx| {
                                s.layer_tools.brush.erase = !erase;
                                cx.notify();
                            })
                        }),
                ),
        )
    }
}

/// Floating pill at the viewport's top left (shade-web mask controls).
pub fn pill(cx: &App) -> Div {
    let style = cx.global::<Style>();
    div()
        .absolute()
        .top(spacing::XS2)
        .left(spacing::XS2)
        .block_mouse_except_scroll()
        .flex()
        .items_center()
        .gap(spacing::XS4)
        .px(spacing::XS3)
        .py(spacing::XS5)
        .rounded_full()
        .border_1()
        .border_color(hsla(0., 0., 1., 0.1))
        .bg(hsla(0., 0., 0., 0.5))
        .text_color(style.text_muted)
}

impl Render for LayerControls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.store.read(cx);
        let root = div().absolute().size_full();
        let Some(view) = state.overlay_view() else {
            return root;
        };
        root.children(self.text_field(state, &view))
            .children(self.quick_controls(state, &view))
            .children(self.brush_controls(state, cx))
    }
}
