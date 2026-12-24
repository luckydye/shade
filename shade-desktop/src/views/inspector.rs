//! Inspector panel (port of the desktop half of `Inspector.tsx`): an Edit /
//! Presets switch on top. Edit shows the layers panel and the selected layer's
//! controls (adjustment sections, or artboard + image info for the image layer,
//! or the text style editor); Presets shows the document-wide presets and
//! snapshots.
//!
//! The view owns UI-only state (HSL tab, scope toggle, the active drag, the
//! value being typed) and the histogram / vectorscope cache; edits go through
//! `Store`.
//!
//! It floats on the right of the viewport, along the bottom, or fills a window
//! of its own (see [`InspectorDock`]); the root view owns where it lives.
use shade_app::editor::LayerKind;

use std::sync::Arc;

use crate::actions::{on_editor_actions, EDITOR_CONTEXT};
use crate::views::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui::{
    canvas, div, prelude::*, px, size, AnyElement, AnyView, App, Context, DispatchPhase,
    Entity, EventEmitter, FocusHandle, FontWeight, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, RenderImage, SharedString, Size, Subscription,
    Task, Window, WindowControlArea,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{h_flex, v_flex, ActiveTheme, Icon, IconName, Selectable, Sizable};
use shade_app::editor::AdjustmentValues;
use libshade::curve::{is_endpoint_point, ControlPoint};
use shade_gpui::canvas_math::scope::{rgb_to_scope_vector, WheelGeometry, SCOPE_TARGETS};
use shade_gpui::icons::{
    ICON_DOCK_BOTTOM, ICON_DOCK_RIGHT, ICON_LAYOUT_HORIZONTAL, ICON_LAYOUT_VERTICAL,
    ICON_PICKER, ICON_POP_OUT, ICON_RESET, ICON_VECTORSCOPE,
};

use crate::views::frame_panel::{field_box, group_label, FramePanel};
use crate::views::inspector_widgets::{
    color_wheel, curve_editor, hsl_wheel, slider_bar, ColorWheelGeometry, ColorWheelView,
    CurveView, SliderBar, WheelView, CURVE_HEIGHT, CURVE_HIT_RADIUS, TONE_CURVE_SIZE,
    WHEEL_HIT_RADIUS,
};
use crate::views::layers_panel::LayersPanel;
use crate::views::presets_panel::PresetsPanel;
use crate::views::text_style::{TextStyleEditor, TextStyleLayout};
use crate::views::toolbar::{segmented, Segment};
use shade_gpui::adjustments::{AdjustmentField, ColorZone, CurveKind, HslChannel};
use shade_gpui::inspector_state::{
    color_wheel_image, hsl_wheel_points, PreviewScopes, COLOR_WHEEL_SIZE, WHEEL_SIZE,
};
use shade_gpui::store::{Store, ViewportChanged};
use shade_gpui::theme::{self, c, palette, radius, spacing, Style, FONT_SIZE_SM};
use shade_gpui::widgets::{
    curve_point_at, dragged_curve_point, new_curve_point, raised,
    CURVE_WELL_PADDING, SLIDER_LABEL_INSET,
};

pub const INSPECTOR_WIDTH_PX: f32 = 280.;
pub const INSPECTOR_WIDTH: Pixels = px(INSPECTOR_WIDTH_PX);
/// Gap between the floating panels and the window edges.
pub const PANEL_INSET_PX: f32 = 12.;
pub const PANEL_INSET: Pixels = px(PANEL_INSET_PX);
/// Height of the inspector docked at the bottom of the viewport: the panel
/// header and a section header above a row of controls that fits.
pub const BOTTOM_DOCK_HEIGHT_PX: f32 = 321.;
/// Dark seam between the section modules of the rack.
pub const RACK_SEAM: Pixels = px(2.);
/// Edge of the docked panel below the rack: as high as the panel's round
/// corners, so the modules can run from side to side with square ones.
pub const RACK_LIP: Pixels = px(11.);
/// Width of one column of a section's controls along the bottom.
pub const BOTTOM_COLUMN_WIDTH: Pixels = px(240.);
/// Along the bottom the curves and wheels shrink so every column fits the
/// dock's height and nothing scrolls vertically.
pub const BOTTOM_CURVE_HEIGHT: Pixels = px(170.);
pub const BOTTOM_COLOR_WHEEL_SIZE: f64 = 160.;
pub const BOTTOM_HSL_WHEEL_SIZE: f64 = 200.;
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

/// Where the inspector lives.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum InspectorDock {
    /// Floating on the right of the viewport, one scrolling column.
    Right,
    /// Floating along the bottom of the viewport, laid out horizontally.
    Bottom,
    /// Filling a window of its own, laid out either way.
    Window { horizontal: bool },
}

impl InspectorDock {
    /// Horizontal: the sections side by side, their controls in columns that
    /// fit the height. Otherwise one scrolling column of foldable sections.
    pub fn horizontal(self) -> bool {
        matches!(
            self,
            InspectorDock::Bottom | InspectorDock::Window { horizontal: true }
        )
    }
}

/// Size of the inspector's own window for its layout: a column like the
/// right dock, or a strip like the bottom dock.
pub fn window_size(horizontal: bool) -> Size<Pixels> {
    match horizontal {
        true => size(px(1200.), px(BOTTOM_DOCK_HEIGHT_PX)),
        false => size(INSPECTOR_WIDTH + px(60.), px(820.)),
    }
}

/// Height of the inspector window's title bar (gpui-component's).
const TITLE_BAR_HEIGHT: Pixels = px(34.);
/// Height of an Edit / Presets segment; the switch adds 4px of padding.
const TAB_HEIGHT: Pixels = px(22.);
/// Width of the Edit / Presets switch in the inspector's window.
const WINDOW_TABS_WIDTH: Pixels = px(150.);

/// The inspector window's title bar: the tab switch and the dock buttons,
/// which drags the window. There are no window controls besides the macOS
/// traffic lights: the dock button closes the window. The switch and the
/// buttons block the drag region beneath them.
pub fn window_title_bar(
    tabs: gpui::Div,
    dock_buttons: impl IntoElement,
    style: Style,
    cx: &App,
) -> AnyElement {
    let is_macos = cfg!(target_os = "macos");
    let is_windows = cfg!(target_os = "windows");
    // The switch sits as far from the edges as from the top and bottom.
    let inset = (TITLE_BAR_HEIGHT - TAB_HEIGHT - px(4.)) / 2.;
    h_flex()
        .id("inspector-title-bar")
        .flex_none()
        .h(TITLE_BAR_HEIGHT)
        .justify_between()
        .gap(spacing::XS4)
        // Room for the traffic lights on macOS.
        .pl(if is_macos { px(80.) } else { inset })
        .pr(inset)
        .bg(cx.theme().title_bar)
        .border_b_1()
        .border_color(style.panel_border)
        // Windows hit-tests the drag region itself.
        .when(is_windows, |bar| bar.window_control_area(WindowControlArea::Drag))
        .when(!is_windows, |bar| {
            bar.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
        })
        .child(tabs.occlude())
        .child(div().flex_none().occlude().child(dock_buttons))
        .into_any_element()
}

pub enum InspectorEvent {
    /// The dock buttons asked to move the inspector.
    Dock(InspectorDock),
    /// The user closed the inspector's own window.
    WindowClosed,
}

impl EventEmitter<InspectorEvent> for Inspector {}

pub struct Inspector {
    pub store: Entity<Store>,
    pub dock: InspectorDock,
    pub tab: InspectorTab,
    pub hsl_channel: HslChannel,
    pub hsl_scope: bool,
    pub drag: Option<Drag>,
    /// Titles of the unfolded sections: only Light starts open. One list for
    /// every layer, so a section stays open or closed across layers.
    pub expanded: Vec<&'static str>,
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
    pub presets_panel: Entity<PresetsPanel>,
    pub text_editor: AnyView,
    pub frame_panel: Entity<FramePanel>,
    /// Tone curve guide as last rendered, in [`TONE_GUIDE_STEPS`] steps.
    pub tone_guide: Option<i64>,
    /// Focused in the inspector's own window, where its key context and the
    /// editor shortcuts live.
    pub focus: FocusHandle,
    pub _subscriptions: Vec<Subscription>,
}

/// Resolution of the tone curve guide: the inspector re-renders for pointer
/// moves only when the guide moves by at least one step.
pub const TONE_GUIDE_STEPS: f64 = 128.;

pub fn tone_guide(state: &Store) -> Option<i64> {
    state
        .tone_sample
        .map(|tone| (tone * TONE_GUIDE_STEPS).round() as i64)
}

impl Inspector {
    pub fn new(
        store: Entity<Store>,
        dock: InspectorDock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let background = cx.new(|cx| ColorPickerState::new(window, cx));
        let presets_panel =
            cx.new(|cx| PresetsPanel::new(store.clone(), dock.horizontal(), window, cx));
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
            cx.subscribe(&store, |this: &mut Self, store, _: &ViewportChanged, cx| {
                let guide = tone_guide(store.read(cx));
                if guide != this.tone_guide {
                    this.tone_guide = guide;
                    cx.notify();
                }
            }),
        ];
        Self {
            store,
            dock,
            tab: InspectorTab::Edit,
            hsl_channel: HslChannel::Red,
            hsl_scope: false,
            drag: None,
            expanded: vec!["Light"],
            scopes: None,
            scopes_task: None,
            dropped: Vec::new(),
            editing: None,
            background,
            layers_panel,
            presets_panel,
            text_editor,
            frame_panel,
            tone_guide: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Follow the store: rebuild scopes for a new backdrop frame, mirror the
    /// artboard background into the color picker.
    pub fn sync(
        &mut self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = store.read(cx);
        // The backdrop renders the whole frame, unlike the preview, which only
        // covers the visible part: scopes must not change with the camera.
        let backdrop = state
            .selected_artboard()
            .and_then(|artboard| artboard.backdrop.as_ref());
        let stale = self.scopes.as_ref().is_none_or(|s| {
            Some(s.source) != backdrop.map(|b| b.image.id)
                || s.wheel.is_some() != self.hsl_scope
        });
        // One computation at a time; when it lands, `sync` runs again and picks
        // up whatever backdrop is current by then.
        if stale && self.scopes_task.is_none() {
            match backdrop {
                None => self.replace_scopes(None),
                Some(backdrop) => {
                    let (image, with_wheel) = (backdrop.image.clone(), self.hsl_scope);
                    let scopes = cx
                        .background_executor()
                        .spawn(async move { PreviewScopes::new(&image, with_wheel) });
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

    /// Carry over what the user set up in `other` (tab, folded sections, HSL
    /// channel and scope) when the inspector moves between windows.
    pub fn adopt_view_state(&mut self, other: &Inspector) {
        self.tab = other.tab;
        self.hsl_channel = other.hsl_channel;
        self.hsl_scope = other.hsl_scope;
        self.expanded = other.expanded.clone();
    }

    /// Side of the HSL vectorscope wheel.
    pub fn hsl_wheel_size(&self) -> f64 {
        match self.dock.horizontal() {
            true => BOTTOM_HSL_WHEEL_SIZE,
            false => WHEEL_SIZE,
        }
    }

    /// Diameter of a color balance wheel disk.
    pub fn color_wheel_size(&self) -> f64 {
        match self.dock.horizontal() {
            true => BOTTOM_COLOR_WHEEL_SIZE,
            false => COLOR_WHEEL_SIZE,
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
        let wheel_size = self.hsl_wheel_size();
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
                    *start_value = store.read(cx).field_value(field);
                    *start_x = x;
                    *fine = event.modifiers.alt;
                }
                let (min, max) = field.range();
                let scale = if *fine { 0.1 } else { 1.0 };
                let value = *start_value + (x - *start_x) / *width * scale * (max - min);
                self.set_field(field, field.stepped(value), cx);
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
                self.set_field(field, field.stepped(value), cx);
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
                *current =
                    dragged_curve_point(kind, *start, event.position - *pointer, *size);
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
                let g = WheelGeometry::new(wheel_size);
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
        self.store.read(cx).field_value(field)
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
        let hit = curve_point_at(kind, &points, event.position, bounds, CURVE_HIT_RADIUS);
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
                let new = new_curve_point(kind, event.position, bounds);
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
        let g = WheelGeometry::new(self.hsl_wheel_size());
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
                    shade_gpui::canvas_math::scope::hsl_to_wheel_point(
                        shade_gpui::canvas_math::scope::HSL_WHEEL_BASE_ANGLES[channel.index()],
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
        let g = ColorWheelGeometry::new(bounds, self.color_wheel_size());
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
            Some(layer) if layer.kind == LayerKind::Adjustment => {
                let values = layer
                    .adjustments
                    .as_ref()
                    .expect("adjustment layer has values");
                self.adjustment_sections(values, state, style, &entity)
            }
            Some(layer) if layer.kind == LayerKind::Text => vec![self.section(
                "Text",
                None,
                style,
                &entity,
                vec![vec![self.text_editor.clone().into_any_element()]],
            )],
            Some(layer) if layer.kind == LayerKind::Group => Vec::new(),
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
        let tabs = segmented(
            &style,
            TAB_HEIGHT,
            [
                tab_segment("inspector-tab-edit", "Edit", InspectorTab::Edit),
                tab_segment("inspector-tab-presets", "Presets", InspectorTab::Presets),
            ],
        )
        .text_size(FONT_SIZE_SM)
        .map(|tabs| match self.dock {
            // In its own window the switch stays compact: the rest of the
            // title bar drags the window.
            InspectorDock::Window { .. } => tabs.w(WINDOW_TABS_WIDTH),
            // Along the bottom the switch keeps the width it has in the column.
            InspectorDock::Bottom => tabs.w(INSPECTOR_WIDTH - spacing::XS4 * 2),
            InspectorDock::Right => tabs.flex_1(),
        });
        let dock_buttons = self.dock_buttons(style, &entity);
        let header = match self.dock {
            // In its own window the header is the title bar: it drags the
            // window and holds the window controls. A press on the switch or
            // the buttons must not start a window move (Windows hit-tests the
            // drag region), so they block it.
            InspectorDock::Window { .. } => {
                window_title_bar(tabs, dock_buttons, style, cx)
            }
            InspectorDock::Right | InspectorDock::Bottom => h_flex()
                .flex_none()
                .justify_between()
                .gap(spacing::XS4)
                .px(spacing::XS4)
                .py(spacing::XS5)
                .border_b_1()
                .border_color(style.panel_border)
                .child(tabs)
                .child(dock_buttons)
                .into_any_element(),
        };

        let docked = !matches!(self.dock, InspectorDock::Window { .. });
        let content: Vec<AnyElement> = match (self.tab, self.dock.horizontal()) {
            // Along the bottom: the layers in a column on the left, then the
            // sections side by side, their controls in columns that fit the
            // height; only the row scrolls, sideways.
            (InspectorTab::Edit, true) => {
                vec![h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        // The layers panel scrolls its own rows below its
                        // header; the opacity row stays at the bottom.
                        v_flex()
                            .id("inspector-layers")
                            .flex_none()
                            .w(INSPECTOR_WIDTH)
                            .h_full()
                            .pb(spacing::XS4)
                            .border_r_1()
                            .border_color(style.panel_border)
                            .child(
                                v_flex()
                                    .min_h_0()
                                    .flex_shrink(1.)
                                    .p(spacing::XS4)
                                    .child(self.layers_panel.clone().into_any_element()),
                            )
                            .children(opacity.map(|row| div().flex_none().child(row))),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(docked, |rack| rack.pb(RACK_LIP))
                            .child(
                                div()
                                    .id("inspector-sections")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .bg(style.well)
                                    .overflow_x_scrollbar()
                                    .child(
                                        h_flex()
                                            .h_full()
                                            .items_start()
                                            .gap(RACK_SEAM)
                                            .children(body),
                                    ),
                            ),
                    )
                    .into_any_element()]
            }
            // One column: the layers and the selected one's opacity stay put
            // above its scrolling sections.
            (InspectorTab::Edit, false) => vec![
                // The border stays on the outside: inside the scroll area it
                // would scroll away with the layers.
                div()
                    .flex_none()
                    .border_b_1()
                    .border_color(style.panel_border)
                    .child(
                        // Capped; the layers panel scrolls its own rows below
                        // its header.
                        v_flex()
                            .id("inspector-layers")
                            .max_h(px(280.))
                            .p(spacing::XS4)
                            .child(self.layers_panel.clone().into_any_element()),
                    )
                    .children(opacity.map(|row| div().pb(spacing::XS4).child(row)))
                    .into_any_element(),
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .when(docked, |rack| rack.pb(RACK_LIP))
                    .child(
                        div()
                            .id("inspector-scroll")
                            .flex_1()
                            .min_h_0()
                            .bg(style.well)
                            .overflow_y_scrollbar()
                            .child(
                                v_flex()
                                    .gap(RACK_SEAM)
                                    .children(body),
                            ),
                    )
                    .into_any_element(),
            ],
            // Presets and snapshots side by side, scrolling sideways.
            (InspectorTab::Presets, true) => vec![div()
                .id("inspector-presets")
                .flex_1()
                .min_h_0()
                .overflow_x_scrollbar()
                .child(self.presets_panel.clone())
                .into_any_element()],
            // The presets panel scrolls its own lists.
            (InspectorTab::Presets, false) => vec![v_flex()
                .flex_1()
                .min_h_0()
                .child(self.presets_panel.clone())
                .into_any_element()],
        };
        let panel = v_flex()
            // Floats over the viewport; presses stay with the panel.
            .occlude()
            .size_full()
            .bg(style.panel)
            .overflow_hidden()
            .when(docked, |panel| {
                panel
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(style.panel_border)
                    .shadow_lg()
            })
            .child(header)
            .children(content);
        let frame = div().children(drag_listener).child(panel);
        match self.dock {
            InspectorDock::Right => frame
                .h_full()
                .w(INSPECTOR_WIDTH + PANEL_INSET)
                .flex_shrink_0()
                .p(PANEL_INSET)
                .pl(px(0.)),
            InspectorDock::Bottom => frame.size_full().p(PANEL_INSET).pt(px(0.)),
            // The window's root view: no app root above to set the text
            // style or handle the editor shortcuts.
            InspectorDock::Window { .. } => {
                let focus = self.focus.clone();
                frame
                    .size_full()
                    .text_color(cx.theme().foreground)
                    .text_size(theme::FONT_SIZE)
                    .track_focus(&self.focus)
                    .key_context(EDITOR_CONTEXT)
                    // A typed value's field goes away with its focus: take
                    // focus back so the shortcuts keep working.
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        if window.focused(cx).is_none() {
                            window.focus(&focus, cx);
                        }
                    })
                    .map(|frame| on_editor_actions(frame, &self.store))
            }
        }
    }
}

impl Inspector {
    /// Docked: dock right / dock at the bottom / open in a window, the
    /// current one selected. In its own window: vertical / horizontal layout,
    /// then the dock that layout goes back to.
    pub fn dock_buttons(&self, style: Style, entity: &Entity<Self>) -> impl IntoElement {
        let button = |id: &'static str, icon, tooltip: &'static str, selected, dock| {
            let target = entity.clone();
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::default().data(icon))
                .selected(selected)
                .tooltip(tooltip)
                .on_click(move |_, window, cx| {
                    target.update(cx, |this, cx| match (this.dock, dock) {
                        // Within its window the inspector only changes layout.
                        (
                            InspectorDock::Window { .. },
                            InspectorDock::Window { horizontal },
                        ) => this.set_window_layout(horizontal, window, cx),
                        _ => cx.emit(InspectorEvent::Dock(dock)),
                    })
                })
        };
        let docks = [
            (
                InspectorDock::Right,
                "dock-right",
                ICON_DOCK_RIGHT,
                "Dock on the right",
            ),
            (
                InspectorDock::Bottom,
                "dock-bottom",
                ICON_DOCK_BOTTOM,
                "Dock at the bottom",
            ),
        ]
        .map(|(dock, id, icon, tooltip)| {
            button(id, icon, tooltip, self.dock == dock, dock)
        });
        let row = h_flex().flex_none().gap(px(2.));
        match self.dock {
            InspectorDock::Window { horizontal } => row
                .child(button(
                    "layout-vertical",
                    ICON_LAYOUT_VERTICAL,
                    "Vertical layout",
                    !horizontal,
                    InspectorDock::Window { horizontal: false },
                ))
                .child(button(
                    "layout-horizontal",
                    ICON_LAYOUT_HORIZONTAL,
                    "Horizontal layout",
                    horizontal,
                    InspectorDock::Window { horizontal: true },
                ))
                .child(
                    div()
                        .mx(spacing::XS5)
                        .w(px(1.))
                        .h(px(14.))
                        .bg(style.panel_border),
                )
                // Back into the main window, where the layout fits.
                .child(match horizontal {
                    true => button(
                        "dock-bottom",
                        ICON_DOCK_BOTTOM,
                        "Dock at the bottom",
                        false,
                        InspectorDock::Bottom,
                    ),
                    false => button(
                        "dock-right",
                        ICON_DOCK_RIGHT,
                        "Dock on the right",
                        false,
                        InspectorDock::Right,
                    ),
                }),
            InspectorDock::Right | InspectorDock::Bottom => {
                row.children(docks).child(button(
                    "dock-window",
                    ICON_POP_OUT,
                    "Open in a window",
                    false,
                    // The window keeps the layout the inspector had docked.
                    InspectorDock::Window {
                        horizontal: self.dock.horizontal(),
                    },
                ))
            }
        }
    }

    /// Lay out the inspector's own window vertically or horizontally, and
    /// reshape the window to suit.
    pub fn set_window_layout(
        &mut self,
        horizontal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert!(
            matches!(self.dock, InspectorDock::Window { .. }),
            "only the inspector's own window changes layout"
        );
        self.set_dock(InspectorDock::Window { horizontal }, cx);
        window.resize(window_size(horizontal));
    }

    /// Move to `dock` within the same window.
    pub fn set_dock(&mut self, dock: InspectorDock, cx: &mut Context<Self>) {
        self.dock = dock;
        self.presets_panel.update(cx, |panel, cx| {
            panel.horizontal = dock.horizontal();
            cx.notify();
        });
        cx.notify();
    }

    /// Opacity of the selected (non-image) layer, below the layer list.
    pub fn opacity_row(
        &self,
        state: &Store,
        style: Style,
        entity: &Entity<Self>,
    ) -> Option<AnyElement> {
        let layer_idx = state.selected_index()?;
        let layer = state
            .layer_info(layer_idx)
            .filter(|layer| !layer.base && layer.kind != LayerKind::Group)?;
        let opacity = layer.opacity;
        let down = entity.clone();
        Some(
            div()
                .px(spacing::XS4)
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
        let tone = self.curve_row(
            CurveKind::Tone,
            values,
            histogram.clone(),
            state.tone_sample,
            style,
            entity,
        );
        // Along the bottom the sliders sit next to the tone curve.
        let light = match self.dock.horizontal() {
            true => vec![
                vec![
                    row(Exposure),
                    row(Gamma),
                    row(Contrast),
                    row(Blacks),
                    row(Whites),
                ],
                vec![tone],
            ],
            false => vec![vec![
                row(Exposure),
                row(Gamma),
                row(Contrast),
                tone,
                row(Blacks),
                row(Whites),
            ]],
        };
        let edited = |fields: &[AdjustmentField]| {
            Some(fields.iter().any(|field| field.is_edited(values)))
        };
        vec![
            self.section(
                "Light",
                edited(&[Exposure, Gamma, Contrast, Blacks, Whites])
                    .map(|on| on || CurveKind::Tone.is_edited(values)),
                style,
                entity,
                light,
            ),
            self.section_with_action(
                "Color",
                edited(&[Temperature, Tint, Saturation, Vibrancy])
                    .map(|on| on || CurveKind::Ls.is_edited(values)),
                Some(picker.into_any_element()),
                style,
                entity,
                vec![
                    vec![row(Temperature), row(Tint), row(Saturation), row(Vibrancy)],
                    vec![self.curve_row(
                        CurveKind::Ls,
                        values,
                        histogram,
                        None,
                        style,
                        entity,
                    )],
                ],
            ),
            self.section(
                "Color Wheels",
                edited(&ColorZone::ALL.map(ColorZone::fields).concat()),
                style,
                entity,
                ColorZone::ALL
                    .into_iter()
                    .map(|zone| vec![self.color_wheel_row(zone, values, style, entity)])
                    .collect(),
            ),
            self.section(
                "HSL",
                edited(
                    &HslChannel::ALL
                        .map(|channel| [HslHue(channel), HslSat(channel), HslLum(channel)])
                        .concat(),
                ),
                style,
                entity,
                self.hsl_section(values, style, entity),
            ),
            self.section(
                "Effects",
                // The grain's size does nothing without grain.
                edited(&[Glow, Vignette, Sharpen, Grain]),
                style,
                entity,
                vec![vec![
                    row(Glow),
                    row(Vignette),
                    row(Sharpen),
                    row(Grain),
                    row(GrainSize),
                ]],
            ),
            self.section(
                "Denoise",
                edited(&[DenoiseLuma, DenoiseChroma]),
                style,
                entity,
                vec![vec![row(DenoiseLuma), row(DenoiseChroma)]],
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
        histogram: Option<libshade::curve::LuminanceHistogram>,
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
                .px(CURVE_WELL_PADDING)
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
                    .pl(SLIDER_LABEL_INSET)
                    .text_size(FONT_SIZE_SM)
                    .text_color(style.text_muted)
                    .child(kind.label()),
            )
            .child(
                div()
                    .bg(style.well)
                    .rounded(radius::SM)
                    .w_full()
                    .h(match (self.dock.horizontal(), kind) {
                        (true, _) => BOTTOM_CURVE_HEIGHT,
                        (_, CurveKind::Tone) => TONE_CURVE_SIZE,
                        (_, CurveKind::Ls) => CURVE_HEIGHT,
                    })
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
                        .size_full(),
                    ),
            )
            .children(labels)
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
                disk_size: self.color_wheel_size(),
                puck: (WheelX(zone).value(values), WheelY(zone).value(values)),
                dragging: matches!(
                    self.drag,
                    Some(Drag::WheelPuck { zone: held, .. }) if held == zone
                ),
            },
            style,
            Box::new(move |event, bounds, _, cx| {
                down.update(cx, |this, cx| {
                    this.color_wheel_down(zone, event, bounds, cx)
                });
            }),
        )
        .size(px(self.color_wheel_size() as f32));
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

    /// Channel tabs and sliders; with the vectorscope on, its wheel takes the
    /// place of the hue and saturation sliders (beside them along the bottom).
    pub fn hsl_section(
        &self,
        values: &AdjustmentValues,
        style: Style,
        entity: &Entity<Self>,
    ) -> Vec<Vec<AnyElement>> {
        let channel = self.hsl_channel;
        let accent = c(channel.accent());
        let toggle = entity.clone();
        let tabs = h_flex()
            .bg(style.well)
            .flex_1()
            .h(px(28.))
            .p(px(2.))
            .gap(px(2.))
            .rounded(px(8.))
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
                        let cap = style.cap.blend(c(tab.accent()).opacity(0.15));
                        raised(d, cap, style).text_color(c(tab.accent()))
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
        let header = div().pb(spacing::XS5).child(header).into_any_element();
        let slider = |field| self.slider_row(field, values, Some(accent), style, entity);
        let lum = slider(AdjustmentField::HslLum(channel));
        if !self.hsl_scope {
            return vec![vec![
                header,
                slider(AdjustmentField::HslHue(channel)),
                slider(AdjustmentField::HslSat(channel)),
                lum,
            ]];
        }
        let wheel = div()
            .flex()
            .justify_center()
            .when(!self.dock.horizontal(), |wheel| wheel.py(spacing::XS4))
            .child(self.wheel(values, style, entity))
            .into_any_element();
        match self.dock.horizontal() {
            true => vec![vec![header, lum], vec![wheel]],
            false => {
                vec![vec![header, wheel, lum]]
            }
        }
    }

    pub fn wheel(
        &self,
        values: &AdjustmentValues,
        style: Style,
        entity: &Entity<Self>,
    ) -> AnyElement {
        let size = self.hsl_wheel_size();
        let g = WheelGeometry::new(size);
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
            .size(px(size as f32))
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
        let frame = self.frame_panel.clone().into_any_element();
        let background_label = group_label("Background", &style).into_any_element();
        let background_box = field_box(&style)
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
            )
            .into_any_element();
        // Along the bottom the background sits beside the frame controls.
        let artboard = match self.dock.horizontal() {
            true => {
                vec![vec![frame], vec![background_label, background_box]]
            }
            false => vec![vec![v_flex()
                .gap(px(6.))
                .child(frame)
                .child(background_label)
                .child(background_box)
                .into_any_element()]],
        };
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
            self.section("Artboard", None, style, entity, artboard),
            self.section(
                "Image",
                None,
                style,
                entity,
                vec![vec![details.into_any_element()]],
            ),
        ]
    }
}

pub fn section_header(title: &'static str, style: Style) -> impl IntoElement {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(style.text)
        .child(title)
}

/// Status light of a module, a bar like the sliders' grips: lit while the
/// module changes the image.
pub fn status_light(on: bool, style: Style) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(3.))
        .h(px(12.))
        .rounded(px(1.))
        .bg(if on { c(palette::BLUE) } else { style.well })
}

impl Inspector {
    /// Foldable section, a module of the rack: a header strip, then its
    /// controls in `columns`: side by side along the bottom, one after another
    /// elsewhere. `edited` drives the status light of sections that adjust the
    /// image.
    pub fn section(
        &self,
        title: &'static str,
        edited: Option<bool>,
        style: Style,
        entity: &Entity<Self>,
        columns: Vec<Vec<AnyElement>>,
    ) -> AnyElement {
        self.section_with_action(title, edited, None, style, entity, columns)
    }

    /// `section` with a control at the right end of its header.
    pub fn section_with_action(
        &self,
        title: &'static str,
        edited: Option<bool>,
        action: Option<AnyElement>,
        style: Style,
        entity: &Entity<Self>,
        columns: Vec<Vec<AnyElement>>,
    ) -> AnyElement {
        // Laid out horizontally everything is in view: no folding.
        let foldable = !self.dock.horizontal();
        let open = !foldable || self.expanded.contains(&title);
        let toggle = entity.clone();
        let body = match self.dock.horizontal() {
            true => h_flex()
                .items_start()
                .gap(spacing::XS3)
                .children(columns.into_iter().map(|column| {
                    v_flex()
                        .flex_none()
                        .w(BOTTOM_COLUMN_WIDTH)
                        .gap(px(3.))
                        .children(column)
                }))
                .into_any_element(),
            false => v_flex()
                .gap(px(3.))
                .children(columns.into_iter().flatten())
                .into_any_element(),
        };
        v_flex()
            .flex_none()
            .bg(style.panel)
            .when(self.dock.horizontal(), |section| section.h_full())
            .child(
                h_flex()
                    .id(title)
                    .h(px(30.))
                    .px(spacing::XS4)
                    .gap(spacing::XS4)
                    .bg(style.surface)
                    .when(foldable, |header| {
                        header
                            .cursor_pointer()
                            .hover(|s| s.bg(style.surface_hover))
                            .child(
                                Icon::new(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .xsmall()
                                .text_color(style.text_faint),
                            )
                    })
                    .child(div().flex_1().child(section_header(title, style)))
                    .children(action)
                    .children(edited.map(|on| status_light(on, style)))
                    .when(foldable, |header| {
                        header.on_click(move |_, _, cx| {
                            toggle.update(cx, |this, cx| {
                                match this.expanded.iter().position(|t| *t == title) {
                                    Some(index) => {
                                        this.expanded.remove(index);
                                    }
                                    None => this.expanded.push(title),
                                }
                                cx.notify();
                            })
                        })
                    }),
            )
            .when(open, |section| {
                section.child(div().px(spacing::XS4).py(px(6.)).child(body))
            })
            .into_any_element()
    }
}
