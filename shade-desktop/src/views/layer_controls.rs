//! Floating viewport controls of the layer tools that own input state: the
//! on-canvas text field and text quick controls (anchored to the text layer
//! with `overlays::anchor`), and the tool settings pills above the tool bar
//! (brush size / softness / erase; gradient kind; crop aspect, orientation,
//! straighten).
//! Pointer handling and painting are the overlays in `shade_gpui::overlays`.

use gpui::{
    canvas, div, hsla, prelude::*, px, Anchor, App, Context, DispatchPhase, Div, Entity,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, SharedString, Stateful,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use gpui_component::menu::PopupMenuItem;
use crate::views::menu::AnimatedDropdownMenu;
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme, Icon, Sizable};
use shade_app::editor::TextBoundsValues;
use shade_canvas::crop::CROP_ASPECT_RATIO_OPTIONS;
use shade_canvas::types::{Point, Rect};

use crate::views::editor::{TOOL_BAR_BOTTOM, TOOL_BAR_HEIGHT};
use crate::views::inspector_widgets::{slider_bar, SliderBar};
use crate::views::text_style::{TextStyleEditor, TextStyleLayout};
use shade_gpui::canvas::{Tool, STRAIGHTEN_MAX};
use shade_gpui::icons::{
    ICON_FLIP_HORIZONTAL, ICON_FLIP_VERTICAL, ICON_ROTATE_CCW, ICON_ROTATE_CW,
};
use shade_gpui::layer_tools::{BrushSettings, GradientShape, BRUSH_RADIUS_RANGE};
use shade_gpui::overlays::anchor::{anchor, Placement};
use shade_gpui::overlays::gradient_mask;
use shade_gpui::overlays::OverlayView;
use shade_gpui::store::Store;
use shade_gpui::theme::{radius, spacing, Style, FONT_SIZE_SM};

/// Gap between the text bounds and the quick controls.
pub const QUICK_CONTROLS_GAP: f64 = 12.0;

/// Tool setting driven by a bar slider in a tool settings pill.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PillField {
    Radius,
    Softness,
    /// Crop straighten angle, in degrees.
    Straighten,
}

impl PillField {
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Radius => BRUSH_RADIUS_RANGE,
            Self::Softness => (0., 1.),
            Self::Straighten => {
                let max = STRAIGHTEN_MAX.to_degrees() as f32;
                (-max, max)
            }
        }
    }

    pub fn value(self, store: &Store) -> f32 {
        match self {
            Self::Radius => store.layer_tools.brush.radius,
            Self::Softness => store.layer_tools.brush.softness,
            Self::Straighten => store
                .crop_straighten()
                .expect("the straighten slider needs an image layer")
                .to_degrees() as f32,
        }
    }

    pub fn default_value(self) -> f32 {
        let brush = BrushSettings::default();
        match self {
            Self::Radius => brush.radius,
            Self::Softness => brush.softness,
            Self::Straighten => 0.,
        }
    }
}

pub struct PillDrag {
    pub field: PillField,
    pub start_x: f32,
    pub start_value: f32,
    pub width: f32,
    pub fine: bool,
}

pub struct LayerControls {
    pub store: Entity<Store>,
    pub text: Entity<TextareaState>,
    pub quick: Entity<TextStyleEditor>,
    pub pill_drag: Option<PillDrag>,
    /// `LayerTools::text_edit_session` the text field was last loaded for.
    pub text_session: u64,
    pub _subscriptions: Vec<Subscription>,
}

impl LayerControls {
    pub fn new(
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx));
        let quick = cx.new(|cx| {
            TextStyleEditor::new(store.clone(), TextStyleLayout::Quick, window, cx)
        });
        let text_sub = cx.subscribe(&text, |this: &mut Self, text, event, cx| {
            let Some(idx) = this.store.read(cx).layer_tools.editing_text else {
                return;
            };
            match event {
                InputEvent::Change => {
                    let content = text.read(cx).value().to_string();
                    this.store
                        .update(cx, |s, cx| s.set_text_content(idx, content, cx));
                }
                InputEvent::Blur => {
                    this.store.update(cx, |s, cx| s.finish_text_editing(cx))
                }
                InputEvent::PressEnter { .. } | InputEvent::Focus => {}
            }
        });
        // Caret and selection are drawn here, from the input's selection.
        let text_observer = cx.observe(&text, |_, _, cx| cx.notify());
        let store_sub =
            cx.observe_in(&store, window, |this: &mut Self, store, window, cx| {
                store.update(cx, |s, cx| s.sync_mask_overlay(cx));
                this.load_text_session(window, cx);
                cx.notify();
            });
        Self {
            store,
            text,
            quick,
            pill_drag: None,
            text_session: 0,
            _subscriptions: vec![text_sub, text_observer, store_sub],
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
        let wraps = state
            .text_layer(idx)
            .is_some_and(|t| t.style.max_width.is_some());
        self.text_session = session;
        self.text.update(cx, |t, cx| {
            // Without a max width the layer never wraps; neither must the
            // input, whose lines drive up/down caret movement.
            t.set_soft_wrap(wraps, window, cx);
            t.set_value(content, window, cx);
            t.focus(window, cx);
            t.select_all(window, cx);
        });
    }

    /// Text field over the layer being edited. The rendered layer shows the
    /// text; the field draws caret and selection from the layer's own layout
    /// and maps clicks onto it. The input under them is invisible and only
    /// takes the keyboard: its own text layout differs from the renderer's
    /// (variable weights, letter spacing).
    pub fn text_field(
        &self,
        state: &Store,
        view: &OverlayView,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let idx = state.layer_tools.editing_text?;
        let layer = state.text_layer(idx)?;
        let layout = layer.layout.as_ref()?;
        let rect = view.rect_to_screen(state.text_bounds(idx)?);
        let font_size = (f64::from(layer.style.size_px) * view.transform.scale).max(1.0);
        let line_height = font_size * f64::from(layer.style.line_height);
        let input = self.text.read(cx);
        let selected = input.selected_range();
        // Artboard rect -> rect relative to the field.
        let local = |r: TextBoundsValues| {
            let s = view.rect_to_screen(Rect {
                x: f64::from(r.x),
                y: f64::from(r.y),
                width: f64::from(r.width),
                height: f64::from(r.height),
            });
            div()
                .absolute()
                .left(px((s.x - rect.x) as f32))
                .top(px((s.y - rect.y) as f32))
                .w(px(s.width as f32))
                .h(px(s.height as f32))
        };
        let highlights = layout
            .selection(selected.clone())
            .into_iter()
            .map(|r| local(r).bg(cx.theme().selection));
        let caret = selected.is_empty().then(|| {
            local(layout.caret(selected.start))
                .w(px(1.5))
                .bg(cx.theme().caret)
        });
        let store = self.store.clone();
        let pressed = cx.entity();
        let dragged = cx.entity();
        Some(
            div()
                .absolute()
                .left(px(rect.x as f32))
                .top(px(rect.y as f32))
                .w(px(rect.width as f32))
                .h(px(rect.height as f32))
                .block_mouse_except_scroll()
                .rounded(radius::XS5)
                .border_1()
                .border_color(hsla(0.55, 0.9, 0.6, 0.8))
                .on_key_down(move |event, _, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        store.update(cx, |s, cx| s.finish_text_editing(cx));
                    }
                })
                .child(
                    div().absolute().size_full().opacity(0.).child(
                        Textarea::new(&self.text)
                            .appearance(false)
                            .h_full()
                            .text_size(px(font_size as f32))
                            .line_height(px(line_height as f32)),
                    ),
                )
                .children(highlights)
                .children(caret)
                .child(
                    // Above the input, so clicks land on the layer's layout
                    // instead of the input's.
                    div()
                        .absolute()
                        .size_full()
                        .block_mouse_except_scroll()
                        .cursor_text()
                        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                            cx.stop_propagation();
                            let extend = event.modifiers.shift;
                            pressed.update(cx, |this, cx| {
                                this.text_pointer(event.position, extend, cx)
                            });
                        })
                        .on_mouse_move(move |event, _, cx| {
                            if event.pressed_button == Some(MouseButton::Left) {
                                dragged.update(cx, |this, cx| {
                                    this.text_pointer(event.position, true, cx)
                                });
                            }
                        }),
                ),
        )
    }

    /// Place the caret at the window `position` in the edited layer, or with
    /// `extend` move the selection's head there.
    pub fn text_pointer(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        let state = self.store.read(cx);
        let Some(view) = state.overlay_view() else {
            return;
        };
        let idx = state
            .layer_tools
            .editing_text
            .expect("the text field is shown while editing");
        let layout = state
            .text_layer(idx)
            .and_then(|t| t.layout.as_ref())
            .expect("the text field is shown for a laid-out layer");
        let at = view.to_artboard(Point {
            x: f64::from(f32::from(position.x)) - view.origin.x,
            y: f64::from(f32::from(position.y)) - view.origin.y,
        });
        let head = layout.offset_at(at.x as f32, at.y as f32);
        self.text.update(cx, |input, cx| {
            let selected = input.selected_range();
            let anchor = match (extend, input.is_selection_reversed()) {
                (false, _) => head,
                (true, false) => selected.start,
                (true, true) => selected.end,
            };
            input.set_selected_range_with_direction(
                anchor.min(head)..anchor.max(head),
                head < anchor,
                cx,
            );
        });
    }

    /// Quick controls under the selected text layer's bounds.
    pub fn quick_controls(
        &self,
        state: &Store,
        view: &OverlayView,
    ) -> Option<gpui::AnyElement> {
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
        let offset = Point {
            x: 0.0,
            y: QUICK_CONTROLS_GAP,
        };
        Some(anchor(
            view,
            state.text_bounds(idx)?,
            Placement::BOTTOM,
            offset,
            controls,
        ))
    }

    /// "Linear | Radial" pill while a gradient mask is edited.
    pub fn gradient_controls(&self, state: &Store, cx: &App) -> Option<impl IntoElement> {
        let (_, shape) = gradient_mask::shown(state)?;
        let radial = matches!(shape, GradientShape::Radial { .. });
        let style = *cx.global::<Style>();
        let button = |id: &'static str, label: &'static str, is_radial: bool| {
            let store = self.store.clone();
            segment(id, label, radial == is_radial, &style).on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.set_gradient_kind(is_radial, cx))
            })
        };
        Some(
            settings_row().child(
                pill(cx).child(
                    segments(&style)
                        .child(button("gradient-linear", "Linear", false))
                        .child(button("gradient-radial", "Radial", true)),
                ),
            ),
        )
    }

    pub fn brush_controls(
        &self,
        state: &Store,
        entity: &Entity<LayerControls>,
        cx: &App,
    ) -> Option<impl IntoElement> {
        if !state.brush_active() {
            return None;
        }
        let brush = &state.layer_tools.brush;
        let erase = brush.erase;
        let style = *cx.global::<Style>();
        let bar = |field, label, value| {
            self.pill_bar(state, entity, field, label, value, style)
        };
        let store = self.store.clone();
        Some(
            settings_row().child(
                pill(cx)
                    .child(bar(
                        PillField::Radius,
                        "Size",
                        format!("{}px", brush.radius.round()),
                    ))
                    .child(separator())
                    .child(bar(
                        PillField::Softness,
                        "Soft",
                        format!("{}%", (brush.softness * 100.).round()),
                    ))
                    .child(separator())
                    .child(
                        segments(&style).child(
                            segment("brush-erase", "Erase", erase, &style)
                                .tooltip(|window, cx| {
                                    Tooltip::new("Erase (or hold Option while painting)")
                                        .build(window, cx)
                                })
                                .on_click(move |_, _, cx| {
                                    store.update(cx, |s, cx| {
                                        s.layer_tools.brush.erase = !erase;
                                        cx.notify();
                                    })
                                }),
                        ),
                    ),
            ),
        )
    }

    /// Bar slider of `field` in a tool settings pill.
    pub fn pill_bar(
        &self,
        state: &Store,
        entity: &Entity<LayerControls>,
        field: PillField,
        label: &'static str,
        value: String,
        style: Style,
    ) -> impl IntoElement {
        let current = field.value(state);
        let (min, max) = field.range();
        let dragging = self
            .pill_drag
            .as_ref()
            .is_some_and(|drag| drag.field == field);
        let target = entity.clone();
        div().w(px(150.)).child(slider_bar(
            format!("pill-{field:?}"),
            SliderBar {
                fraction: ((current - min) / (max - min)).clamp(0., 1.),
                accent: None,
                dragging,
            },
            div().child(label).into_any_element(),
            div().child(value).into_any_element(),
            style,
            Box::new(move |event, bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                target.update(cx, |this, cx| this.pill_down(field, event, width, cx));
            }),
        ))
    }

    /// Crop tool settings: aspect preset, quarter turns, flips, straighten.
    pub fn crop_controls(
        &self,
        state: &Store,
        entity: &Entity<LayerControls>,
        cx: &App,
    ) -> Option<impl IntoElement> {
        if state.canvas.tool != Tool::Crop {
            return None;
        }
        let straighten = state.crop_straighten()?.to_degrees();
        let style = *cx.global::<Style>();
        let current = state.canvas.crop_aspect;
        let (_, aspect_label) = CROP_ASPECT_RATIO_OPTIONS
            .into_iter()
            .find(|(preset, _)| *preset == current)
            .expect("the crop aspect is a listed preset");
        let store = self.store.clone();
        let aspect = Button::new("crop-aspect")
            .ghost()
            .small()
            .label(aspect_label)
            .tooltip("Aspect ratio")
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut menu, _, _| {
                for (preset, label) in CROP_ASPECT_RATIO_OPTIONS {
                    let store = store.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(preset == current)
                            .on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| s.set_crop_aspect(preset, cx))
                            }),
                    );
                }
                menu
            });
        let action = |id: &'static str,
                      icon: &'static [u8],
                      tooltip: &'static str,
                      apply: fn(&mut Store, &mut Context<Store>)| {
            let store = self.store.clone();
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::default().data(icon))
                .tooltip(tooltip)
                .on_click(move |_, _, cx| store.update(cx, apply))
        };
        Some(
            settings_row().child(
                pill(cx)
                    .child(aspect)
                    .child(separator())
                    .child(action(
                        "crop-rotate-ccw",
                        ICON_ROTATE_CCW,
                        "Rotate left",
                        |s, cx| s.rotate_crop_quarter(false, cx),
                    ))
                    .child(action(
                        "crop-rotate-cw",
                        ICON_ROTATE_CW,
                        "Rotate right",
                        |s, cx| s.rotate_crop_quarter(true, cx),
                    ))
                    .child(action(
                        "crop-flip-h",
                        ICON_FLIP_HORIZONTAL,
                        "Flip horizontal",
                        |s, cx| s.flip_crop(true, cx),
                    ))
                    .child(action(
                        "crop-flip-v",
                        ICON_FLIP_VERTICAL,
                        "Flip vertical",
                        |s, cx| s.flip_crop(false, cx),
                    ))
                    .child(separator())
                    .child(self.pill_bar(
                        state,
                        entity,
                        PillField::Straighten,
                        "Straighten",
                        format!("{straighten:.1}°"),
                        style,
                    )),
            ),
        )
    }

    pub fn pill_down(
        &mut self,
        field: PillField,
        event: &MouseDownEvent,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        if event.click_count >= 2 {
            self.set_field(field, field.default_value(), cx);
            return;
        }
        let value = field.value(self.store.read(cx));
        if field == PillField::Straighten {
            self.store.update(cx, |s, _| s.begin_live_edits());
        }
        self.pill_drag = Some(PillDrag {
            field,
            start_x: f32::from(event.position.x),
            start_value: value,
            width: width.max(1.),
            fine: event.modifiers.alt,
        });
        cx.notify();
    }

    pub fn pill_drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = &self.pill_drag else {
            return;
        };
        let (field, start_x, start_value, width, fine) = (
            drag.field,
            drag.start_x,
            drag.start_value,
            drag.width,
            drag.fine,
        );
        let (min, max) = field.range();
        let scale = if fine { 0.1 } else { 1.0 };
        let value = start_value
            + (f32::from(event.position.x) - start_x) / width * scale * (max - min);
        self.set_field(field, value.clamp(min, max), cx);
        cx.notify();
    }

    pub fn pill_drag_end(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.pill_drag.take() else {
            return;
        };
        if drag.field == PillField::Straighten {
            self.store.update(cx, |s, _| s.end_live_edits());
        }
        cx.notify();
    }

    pub fn set_field(&mut self, field: PillField, value: f32, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            match field {
                PillField::Radius => s.layer_tools.brush.radius = value,
                PillField::Softness => s.layer_tools.brush.softness = value,
                PillField::Straighten => {
                    s.set_crop_straighten(f64::from(value).to_radians(), cx)
                }
            }
            cx.notify();
        });
    }
}

/// Thin vertical divider between groups of a tool settings pill.
pub fn separator() -> Div {
    div().h(px(14.)).w(px(1.)).bg(hsla(0., 0., 1., 0.2))
}

/// Bottom-centered row directly above the tool bar that hosts the active
/// tool's settings pill.
pub fn settings_row() -> Div {
    div()
        .absolute()
        .bottom(TOOL_BAR_BOTTOM + TOOL_BAR_HEIGHT + spacing::XS4)
        .left_0()
        .right_0()
        .flex()
        .justify_center()
}

/// Floating pill of the active tool's settings, styled like the tool bar.
pub fn pill(cx: &App) -> Div {
    let style = cx.global::<Style>();
    div()
        .block_mouse_except_scroll()
        .flex()
        .items_center()
        .gap(spacing::XS4)
        .px(spacing::XS3)
        .h(TOOL_BAR_HEIGHT)
        .rounded(radius::LG)
        .border_1()
        .border_color(style.panel_border)
        .bg(style.panel)
        .shadow_lg()
        .text_color(style.text_muted)
}

/// Segmented-control track for the tool settings pill.
pub fn segments(style: &Style) -> Div {
    div()
        .flex()
        .h(px(28.))
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(6.))
        .bg(style.slider_track)
}

/// One segment of a [`segments`] track. Selected segments get the active
/// surface; the rest stay muted and light up on hover.
pub fn segment(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    style: &Style,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let label: SharedString = label.into();
    div()
        .id(id)
        .h_full()
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .cursor_pointer()
        .text_size(FONT_SIZE_SM)
        .map(|segment| match selected {
            true => segment.bg(style.surface_active).text_color(style.text),
            false => segment
                .text_color(style.text_muted)
                .hover(|s| s.bg(style.surface_hover).text_color(style.text)),
        })
        .child(label)
}

impl Render for LayerControls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let state = self.store.read(cx);
        let root = div().absolute().size_full();
        let Some(view) = state.overlay_view() else {
            return root;
        };
        // Bar-slider drags track the pointer globally, like the inspector's.
        let drag_listener = self.pill_drag.is_some().then(|| {
            let moved = entity.clone();
            let ended = entity.clone();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            moved.update(cx, |this, cx| this.pill_drag_move(event, cx));
                        }
                    });
                    window.on_mouse_event(
                        move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble
                                && event.button == MouseButton::Left
                            {
                                ended.update(cx, |this, cx| {
                                    this.pill_drag_end(window, cx)
                                });
                            }
                        },
                    );
                },
            )
            .absolute()
            .size_0()
        });
        root.children(drag_listener)
            .children(self.text_field(state, &view, cx))
            .children(self.quick_controls(state, &view))
            .children(self.gradient_controls(state, cx))
            .children(self.brush_controls(state, &entity, cx))
            .children(self.crop_controls(state, &entity, cx))
    }
}
