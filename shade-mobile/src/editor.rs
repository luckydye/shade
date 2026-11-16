//! Editor screen: one photo on a black full-bleed stage, a floating back
//! button and the adjustments in a drawer at the bottom.
//!
//! On the stage a finger drags the image freely, two fingers pinch to zoom
//! and pan, and a double tap toggles zoom.
//! The drawer's handle follows the finger and settles at the nearest of its
//! heights; a tap on it opens or closes it. In the drawer, GPUI's recognizer
//! turns pans into scroll events locked to their dominant axis: a horizontal
//! pan on a row scrubs its value, a vertical one scrolls the list. GPUI does
//! not recognize pinches yet.

use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, App, Context, DispatchPhase, Entity, Hitbox,
    HitboxBehavior, MouseButton, PinchEvent, Pixels, Point, ScrollEvent, ScrollHandle,
    TouchDragEvent, TouchPhase, Window,
};
use gpui_component::button::Button;
use gpui_component::{Icon, IconName};
use shade_gpui::adjustments::{AdjustmentField, ColorZone, HslChannel};
use shade_gpui::canvas::point;
use shade_gpui::inspector_state::color_wheel_image;
use shade_gpui::stage::paint_stage;
use shade_gpui::store::Store;
use shade_gpui::theme::{self, radius, Style};
use shade_gpui::transition::ease_out_cubic;
use shade_gpui::widgets::{
    paint_color_wheel, slider_track, ColorWheelGeometry, ColorWheelView, SliderBar,
};

/// Zoom steps of a double tap on the stage.
pub const DOUBLE_TAP_ZOOM_STEPS: i32 = 4;
/// A touch that moves less than this is a tap.
pub const TAP_SLOP: f32 = 10.;
/// Two taps this close in time and space are a double tap.
pub const DOUBLE_TAP_INTERVAL: Duration = Duration::from_millis(300);
pub const DOUBLE_TAP_DISTANCE: f32 = 40.;
pub const BACK_BUTTON_SIZE: f32 = 40.;
pub const DRAWER_HANDLE_HEIGHT: f32 = 36.;
/// Heights the drawer's content settles at, as shares of the screen height.
/// Side of the color wheel in the drawer, and height of its zone buttons.
pub const MOBILE_WHEEL_SIZE: f64 = 232.;
pub const WHEEL_ZONE_HEIGHT: f32 = 36.;
pub const DRAWER_DETENTS: [f32; 3] = [0., 0.4, 0.75];
/// How long the drawer takes to ease to its height after a release or tap.
pub const DRAWER_SETTLE: Duration = Duration::from_millis(280);
/// How far ahead a released drawer coasts at its last speed before it
/// settles at the nearest detent.
pub const DRAWER_FLICK: Duration = Duration::from_millis(150);
/// Desktop's bar slider at touch height: its height, the space between two
/// and its text size.
pub const SLIDER_HEIGHT: f32 = 36.;
/// From this window width (an iPad, a phone in landscape) the adjustments are
/// a panel on the right, as on desktop, rather than the drawer; the panel's
/// width and its inset from the edges.
pub const SIDE_PANEL_MIN_WIDTH: f32 = 700.;
pub const SIDE_PANEL_WIDTH: f32 = 300.;
pub const SIDE_PANEL_INSET: f32 = 12.;
pub const SLIDER_GAP: f32 = 6.;
pub const SLIDER_TEXT_SIZE: f32 = 15.;
/// Horizontal pan distance that scrubs a field across its whole range.
pub const SCRUB_TRAVEL: f32 = 600.;

/// Drawer sections and their fields.
pub const SECTIONS: &[(&str, &[AdjustmentField])] = {
    use AdjustmentField::*;
    &[
        ("Light", &[Exposure, Gamma, Contrast, Blacks, Whites]),
        ("Color", &[Temperature, Tint, Saturation, Vibrancy]),
        ("Effects", &[Glow, Vignette, Sharpen, Grain, GrainSize]),
        ("Denoise", &[DenoiseLuma, DenoiseChroma]),
    ]
};

/// A pan over a drawer row, from its start until the finger lifts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scrub {
    /// No pan running (momentum after a release also lands here).
    Idle,
    /// Started; its axis is still unknown.
    Undecided,
    /// Vertical: scrolls the drawer.
    Scrolling,
    /// Horizontal: scrubs `field`, unrounded value `raw`.
    Active { field: AdjustmentField, raw: f32 },
}

pub struct EditorScreen {
    pub store: Entity<Store>,
    /// Height of the drawer's content (0 when only the handle shows).
    pub drawer_height: f32,
    /// The finger on the drawer's handle.
    pub drawer_drag: Option<DrawerDrag>,
    /// The drawer easing from one height to another (from, to, since) after a
    /// release or tap.
    pub drawer_settle: Option<(f32, f32, Instant)>,
    pub drawer_scroll: ScrollHandle,
    pub scrub: Scrub,
    /// Last position of the finger dragging the stage.
    pub stage_drag: Option<Point<Pixels>>,
    /// When and where the last tap on the stage ended, to spot double taps.
    pub last_tap: Option<(Instant, Point<Pixels>)>,
    /// The point between the pinching fingers at the last pinch step.
    pub pinch_center: Option<Point<Pixels>>,
    /// The color wheel shown in the drawer.
    pub wheel_zone: ColorZone,
    /// A finger moving that wheel's puck.
    pub wheel_drag: Option<WheelDrag>,
    /// When the wheel was last tapped, to spot double taps (which reset it).
    pub wheel_last_tap: Option<Instant>,
    /// The channel the HSL sliders edit.
    pub hsl_channel: HslChannel,
}

/// A finger on a color wheel: the puck moves by the finger's travel from
/// where it was (so the finger never hides a jump).
#[derive(Clone, Copy, Debug)]
pub struct WheelDrag {
    pub zone: ColorZone,
    /// The puck where the finger came down.
    pub start: (f32, f32),
    /// Pixels per unit of puck travel.
    pub scale: f32,
    /// Whether it moved past the tap slop (else it is a tap).
    pub moved: bool,
}

/// A finger dragging the drawer's handle.
#[derive(Clone, Copy, Debug)]
pub struct DrawerDrag {
    pub start_y: f32,
    pub start_height: f32,
    /// Whether it moved past the tap slop (else it is a tap).
    pub moved: bool,
    /// Its last position and when.
    pub last: (f32, Instant),
    /// Its speed upward at the last step, in pixels per second.
    pub velocity: f32,
}

impl EditorScreen {
    pub fn new(store: Entity<Store>) -> Self {
        Self {
            store,
            drawer_height: 0.,
            drawer_drag: None,
            drawer_settle: None,
            drawer_scroll: ScrollHandle::new(),
            scrub: Scrub::Idle,
            stage_drag: None,
            last_tap: None,
            pinch_center: None,
            wheel_zone: ColorZone::Gamma,
            wheel_drag: None,
            wheel_last_tap: None,
            hsl_channel: HslChannel::Red,
        }
    }

    /// A step of a pinch on the stage: the image moves with the point between
    /// the fingers and zooms about it (a trackpad pinch only zooms).
    pub fn stage_pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let center = event.position;
        let last = match event.phase {
            TouchPhase::Started => None,
            // The end reports where the remaining finger is, not a midpoint:
            // moving there would jump.
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.pinch_center = None;
                return;
            }
            TouchPhase::Moved => self.pinch_center,
        };
        self.pinch_center = Some(center);
        self.store.update(cx, |s, cx| {
            if let Some(last) = last {
                s.scroll(point(center), point(center - last), true, false, cx);
            }
            s.pinch(point(center), f64::from(event.delta), cx)
        });
    }

    /// A step of a finger dragging the stage: the image follows it.
    pub fn stage_drag(&mut self, event: &TouchDragEvent, cx: &mut Context<Self>) {
        match event.phase {
            TouchPhase::Started => self.stage_drag = Some(event.position),
            TouchPhase::Moved => {
                // Steps of drags claimed elsewhere (the drawer) arrive too.
                let Some(last) = self.stage_drag.as_mut() else {
                    return;
                };
                let delta = event.position - std::mem::replace(last, event.position);
                self.store.update(cx, |s, cx| {
                    s.scroll(point(event.position), point(delta), true, false, cx)
                });
            }
            TouchPhase::Ended => {
                if self.stage_drag.take().is_some() {
                    self.stage_touch_ended(event.start_position, event.position, cx);
                }
            }
            // A second finger turned the drag into a pinch: no tap.
            TouchPhase::Cancelled => {
                self.stage_drag = None;
                self.last_tap = None;
            }
        }
    }

    /// A touch on the stage lifted: a second tap close to the first toggles zoom.
    pub fn stage_touch_ended(
        &mut self,
        start: Point<Pixels>,
        end: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if distance(start, end) >= TAP_SLOP {
            self.last_tap = None;
            return;
        }
        let now = Instant::now();
        let double = self.last_tap.is_some_and(|(at, position)| {
            now - at <= DOUBLE_TAP_INTERVAL
                && distance(position, end) < DOUBLE_TAP_DISTANCE
        });
        if double {
            self.last_tap = None;
            self.store
                .update(cx, |s, cx| s.toggle_zoom(DOUBLE_TAP_ZOOM_STEPS, cx));
        } else {
            self.last_tap = Some((now, end));
        }
    }

    /// A step of a finger on the drawer's handle (`screen_height` sizes the
    /// detents): the drawer follows it once it moved past the tap slop and,
    /// released, settles at the detent nearest to where it would coast (so a
    /// flick reaches the next one); a tap opens a closed drawer halfway and
    /// closes an open one.
    pub fn drag_drawer(
        &mut self,
        event: &TouchDragEvent,
        screen_height: f32,
        cx: &mut Context<Self>,
    ) {
        let detents = DRAWER_DETENTS.map(|share| share * screen_height);
        let y = f32::from(event.position.y);
        let now = Instant::now();
        match event.phase {
            TouchPhase::Started => {
                // Caught mid-way: it stays where it is and follows the finger.
                self.drawer_settle = None;
                self.drawer_drag = Some(DrawerDrag {
                    start_y: y,
                    start_height: self.drawer_height,
                    moved: false,
                    last: (y, now),
                    velocity: 0.,
                })
            }
            TouchPhase::Moved => {
                let Some(drag) = &mut self.drawer_drag else {
                    return;
                };
                drag.moved |= (y - drag.start_y).abs() >= TAP_SLOP;
                let (last_y, last_at) = drag.last;
                let elapsed = (now - last_at).as_secs_f32();
                if elapsed > 0. {
                    // Upward is positive: the drawer grows. Smoothed: single
                    // steps are noisy.
                    let step = (last_y - y) / elapsed;
                    drag.velocity = drag.velocity * 0.4 + step * 0.6;
                }
                drag.last = (y, now);
                if drag.moved {
                    self.drawer_height =
                        (drag.start_height + drag.start_y - y).clamp(0., detents[2]);
                }
            }
            TouchPhase::Ended => {
                let Some(drag) = self.drawer_drag.take() else {
                    return;
                };
                let target = match drag.moved {
                    // A tap opens a closed drawer halfway and closes an open one.
                    false if drag.start_height == 0. => detents[1],
                    false => 0.,
                    // Where the drawer would coast to, so a flick reaches the
                    // next height in its direction.
                    true => {
                        // A finger that rested before lifting does not flick.
                        let velocity = match now - drag.last.1 < DRAWER_FLICK {
                            true => drag.velocity,
                            false => 0.,
                        };
                        let coasted =
                            self.drawer_height + velocity * DRAWER_FLICK.as_secs_f32();
                        detents
                            .into_iter()
                            .min_by(|a, b| {
                                (a - coasted).abs().total_cmp(&(b - coasted).abs())
                            })
                            .expect("there are detents")
                    }
                };
                self.settle_drawer(target);
            }
            // Taken from the handle (a second finger, the system): back to
            // where it was.
            TouchPhase::Cancelled => {
                let Some(drag) = self.drawer_drag.take() else {
                    return;
                };
                self.settle_drawer(drag.start_height);
            }
        }
        cx.notify();
    }

    /// A step of a finger on the color wheel in `bounds`: the puck follows
    /// its travel, live; a double tap resets the wheel.
    pub fn drag_wheel(
        &mut self,
        event: &TouchDragEvent,
        bounds: gpui::Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        use AdjustmentField::{WheelX, WheelY};
        match event.phase {
            TouchPhase::Started => {
                let zone = self.wheel_zone;
                let state = self.store.read(cx);
                self.wheel_drag = Some(WheelDrag {
                    zone,
                    start: (
                        state.field_value(WheelX(zone)),
                        state.field_value(WheelY(zone)),
                    ),
                    scale: ColorWheelGeometry::new(bounds, MOBILE_WHEEL_SIZE)
                        .puck_scale(),
                    moved: false,
                });
                self.store.update(cx, |s, _| s.begin_live_edits());
            }
            TouchPhase::Moved => {
                let Some(drag) = &mut self.wheel_drag else {
                    return;
                };
                drag.moved |= distance(event.start_position, event.position) >= TAP_SLOP;
                if !drag.moved {
                    return;
                }
                let travel = event.position - event.start_position;
                let x = drag.start.0 + f32::from(travel.x) / drag.scale;
                let y = drag.start.1 + f32::from(travel.y) / drag.scale;
                let zone = drag.zone;
                self.store.update(cx, |s, cx| {
                    s.set_wheel_puck(zone, x, y, cx);
                    s.defer_final_preview(cx);
                });
            }
            TouchPhase::Ended => {
                let Some(drag) = self.wheel_drag.take() else {
                    return;
                };
                self.store.update(cx, |s, _| s.end_live_edits());
                if drag.moved {
                    self.wheel_last_tap = None;
                    return;
                }
                let now = Instant::now();
                match self
                    .wheel_last_tap
                    .take()
                    .filter(|at| now - *at <= DOUBLE_TAP_INTERVAL)
                {
                    Some(_) => {
                        self.store.update(cx, |s, cx| s.reset_wheel(drag.zone, cx))
                    }
                    None => self.wheel_last_tap = Some(now),
                }
            }
            // Taken away (a second finger, the system): the puck goes back.
            TouchPhase::Cancelled => {
                let Some(drag) = self.wheel_drag.take() else {
                    return;
                };
                self.store.update(cx, |s, cx| {
                    s.set_wheel_puck(drag.zone, drag.start.0, drag.start.1, cx);
                    s.end_live_edits();
                });
            }
        }
        cx.notify();
    }

    /// Ease the drawer from its current height to `target`.
    pub fn settle_drawer(&mut self, target: f32) {
        self.drawer_settle = Some((self.drawer_height, target, Instant::now()));
    }

    /// Advance the drawer's easing to now; returns whether it still moves.
    pub fn step_drawer(&mut self) -> bool {
        let Some((from, to, since)) = self.drawer_settle else {
            return false;
        };
        let t = (since.elapsed().as_secs_f32() / DRAWER_SETTLE.as_secs_f32()).min(1.);
        self.drawer_height = from + (to - from) * ease_out_cubic(t);
        if t >= 1. {
            self.drawer_settle = None;
        }
        t < 1.
    }

    /// Whether the drawer is dragged or easing: the stage resizes with every
    /// frame then.
    pub fn drawer_moving(&self) -> bool {
        self.drawer_drag.is_some_and(|drag| drag.moved) || self.drawer_settle.is_some()
    }

    /// A pan step over `field`'s row; returns whether it scrubbed (and so must
    /// not scroll the drawer).
    pub fn scrub_step(
        &mut self,
        field: AdjustmentField,
        phase: TouchPhase,
        delta: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if phase == TouchPhase::Started {
            self.scrub = Scrub::Undecided;
        }
        if self.scrub == Scrub::Undecided && (dx != 0. || dy != 0.) {
            self.scrub = match dx.abs() > dy.abs() {
                true => {
                    self.store.update(cx, |s, _| s.begin_live_edits());
                    Scrub::Active {
                        field,
                        raw: self.store.read(cx).field_value(field),
                    }
                }
                false => Scrub::Scrolling,
            };
        }
        let scrubbing = matches!(self.scrub, Scrub::Active { .. });
        if let Scrub::Active { field, raw } = &mut self.scrub {
            let (min, max) = field.range();
            *raw = field.clamp(*raw + dx / SCRUB_TRAVEL * (max - min));
            let (field, value) = (*field, field.stepped(*raw));
            self.store.update(cx, |s, cx| {
                s.set_adjustment(field, value, cx);
                s.defer_final_preview(cx);
            });
        }
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            if scrubbing {
                self.store.update(cx, |s, _| s.end_live_edits());
            }
            self.scrub = Scrub::Idle;
        }
        scrubbing
    }
}

impl Render for EditorScreen {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let insets = window.insets().effective();
        let style = *cx.global::<Style>();
        let store = self.store.clone();
        if self.drawer_settle.is_some() {
            match self.step_drawer() {
                true => window.request_animation_frame(),
                // Settled: observers (the root view unfreezing the preview)
                // see it.
                false => cx.notify(),
            }
        }
        // Wide screens (iPad) put the adjustments in a panel on the right, as
        // on desktop; narrower ones in the drawer.
        let wide = window.viewport_size().width >= px(SIDE_PANEL_MIN_WIDTH);
        let stage_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .mt(insets.top)
            .when(wide, |area| area.mb(insets.bottom).ml(insets.left))
            .overflow_hidden()
            .child(stage(cx.entity(), store.clone()).absolute().size_full());
        div()
            .relative()
            .size_full()
            .flex()
            .map(|screen| match wide {
                true => screen.flex_row(),
                false => screen.flex_col(),
            })
            .bg(gpui::black())
            .child(stage_area)
            .child(back_button(&store, insets.top, insets.left))
            .map(|screen| match wide {
                true => screen.child(side_panel(self, &style, insets, cx)),
                false => screen.child(drawer(self, &style, insets.bottom, cx)),
            })
    }
}

pub fn back_button(store: &Entity<Store>, top: Pixels, left: Pixels) -> impl IntoElement {
    let store = store.clone();
    div()
        .id("back")
        .absolute()
        .top(top + px(8.))
        .left(left + px(12.))
        .size(px(BACK_BUTTON_SIZE))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::white().opacity(0.18))
        // Its touches must not reach the stage below, which claims them as drags.
        .occlude()
        .child(Icon::new(IconName::ChevronLeft).text_color(gpui::white()))
        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.show_library(cx)))
}

pub fn drawer(
    screen: &EditorScreen,
    style: &Style,
    bottom_inset: Pixels,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    let entity = cx.entity();
    let handle = div()
        .relative()
        .h(px(DRAWER_HANDLE_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(36.))
                .h(px(4.))
                .rounded_full()
                .bg(style.text_faint),
        )
        .child(
            touch_drag_area(move |event, window, cx| {
                let screen_height = f32::from(window.viewport_size().height);
                entity.update(cx, |this, cx| this.drag_drawer(event, screen_height, cx));
            })
            .absolute()
            .size_full(),
        );
    div()
        .flex_none()
        .pb(bottom_inset)
        .rounded_t(px(16.))
        .bg(style.panel)
        .child(handle)
        .when(screen.drawer_height > 0., |drawer| {
            drawer.child(adjustments(screen, style, cx).h(px(screen.drawer_height)))
        })
}

/// The adjustments in a floating panel on the right, like desktop's
/// inspector, clear of the system insets.
pub fn side_panel(
    screen: &EditorScreen,
    style: &Style,
    insets: gpui::Edges<Pixels>,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    let inset = px(SIDE_PANEL_INSET);
    div()
        .h_full()
        .flex_none()
        .pt(insets.top + inset)
        .pb(insets.bottom + inset)
        .pr(insets.right + inset)
        .pl(inset)
        .child(
            div()
                // Floats over the stage; touches stay with the panel.
                .occlude()
                .w(px(SIDE_PANEL_WIDTH))
                .h_full()
                .rounded(radius::LG)
                .border_1()
                .border_color(style.panel_border)
                .bg(style.panel)
                .shadow_lg()
                .overflow_hidden()
                .child(adjustments(screen, style, cx).size_full().pt_1()),
        )
}

/// The adjustment controls, scrolling; the caller sizes them.
pub fn adjustments(
    screen: &EditorScreen,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> gpui::Stateful<gpui::Div> {
    let state = screen.store.read(cx);
    let body = match state.adjustment_layer() {
        None => {
            let store = screen.store.clone();
            div()
                .p_4()
                .flex()
                .justify_center()
                .child(
                    Button::new("add-adjustments")
                        .label("Add Adjustments")
                        .on_click(move |_, _, cx| {
                            store.update(cx, |s, cx| s.add_adjustment_layer(cx))
                        }),
                )
                .into_any_element()
        }
        Some(_) => div()
            .flex()
            .flex_col()
            .children(SECTIONS.iter().flat_map(|(title, fields)| {
                let section = div()
                    .flex()
                    .flex_col()
                    .child(section_title(title, style))
                    .children(
                        fields
                            .iter()
                            .map(|&field| slider_row(field, screen, state, style, cx)),
                    )
                    .into_any_element();
                // The wheels and HSL follow the color sliders, as on desktop.
                let color = (*title == "Color").then(|| {
                    [
                        color_wheels(screen, state, style, cx).into_any_element(),
                        hsl(screen, state, style, cx).into_any_element(),
                    ]
                });
                std::iter::once(section).chain(color.into_iter().flatten())
            }))
            .into_any_element(),
    };
    div()
        .id("adjustments")
        .overflow_y_scroll()
        .track_scroll(&screen.drawer_scroll)
        .child(body)
}

pub fn section_title(title: &str, style: &Style) -> impl IntoElement {
    div()
        .px_4()
        .pt_3()
        .pb_1()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(style.text_muted)
        .child(title.to_uppercase())
}

/// Desktop's color wheels: a zone to pick (lift, gamma, gain), its wheel —
/// drag the puck, double tap to reset — and its exposure and saturation.
pub fn color_wheels(
    screen: &EditorScreen,
    state: &Store,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    use AdjustmentField::{WheelExposure, WheelSaturation, WheelX, WheelY};
    let zone = screen.wheel_zone;
    let view = ColorWheelView {
        image: color_wheel_image(),
        disk_size: MOBILE_WHEEL_SIZE,
        puck: (
            state.field_value(WheelX(zone)),
            state.field_value(WheelY(zone)),
        ),
    };
    let (entity, style_copy) = (cx.entity(), *style);
    let wheel = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            paint_color_wheel(bounds, &view, style_copy, window);
            on_touch_drag(&hitbox, window, move |event, _, cx| {
                entity.update(cx, |this, cx| this.drag_wheel(event, bounds, cx))
            });
        },
    )
    .size(px(MOBILE_WHEEL_SIZE as f32));
    let zones = ColorZone::ALL
        .into_iter()
        .enumerate()
        .map(|(index, option)| {
            let entity = cx.entity();
            let selected = option == zone;
            div()
                .id(("wheel-zone", index))
                .px_4()
                .h(px(WHEEL_ZONE_HEIGHT))
                .rounded_full()
                .flex()
                .items_center()
                .text_sm()
                .text_color(match selected {
                    true => style.text,
                    false => style.text_muted,
                })
                .when(selected, |zone| zone.bg(gpui::white().opacity(0.15)))
                .active(|zone| zone.bg(gpui::white().opacity(0.1)))
                .child(option.label())
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.wheel_zone = option;
                        cx.notify();
                    })
                })
        });
    div()
        .flex()
        .flex_col()
        .child(section_title("Color Wheels", style))
        .child(div().py_1().flex().justify_center().gap_1().children(zones))
        .child(div().py_2().flex().justify_center().child(wheel))
        .child(slider_row(WheelExposure(zone), screen, state, style, cx))
        .child(slider_row(WheelSaturation(zone), screen, state, style, cx))
}

/// Desktop's HSL section: a channel to pick (red, green, blue) and its hue,
/// saturation and luminance, filled in the channel's color.
pub fn hsl(
    screen: &EditorScreen,
    state: &Store,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    use AdjustmentField::{HslHue, HslLum, HslSat};
    let channel = screen.hsl_channel;
    let tabs = HslChannel::ALL.into_iter().map(|option| {
        let entity = cx.entity();
        let selected = option == channel;
        let accent = theme::c(option.accent());
        div()
            .id(("hsl-channel", option.index()))
            .px_4()
            .h(px(WHEEL_ZONE_HEIGHT))
            .rounded_full()
            .flex()
            .items_center()
            .text_sm()
            .text_color(match selected {
                true => accent,
                false => style.text_muted,
            })
            .when(selected, |tab| tab.bg(accent.opacity(0.15)))
            .active(|tab| tab.bg(gpui::white().opacity(0.1)))
            .child(option.label())
            .on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| {
                    this.hsl_channel = option;
                    cx.notify();
                })
            })
    });
    div()
        .flex()
        .flex_col()
        .child(section_title("HSL", style))
        .child(div().py_1().flex().justify_center().gap_1().children(tabs))
        .children(
            [HslHue(channel), HslSat(channel), HslLum(channel)]
                .map(|field| slider_row(field, screen, state, style, cx)),
        )
}

/// Desktop's bar slider at touch height: label inside on the left, value on
/// the right, filled up to where the value sits in its range. Pan sideways
/// to scrub, double tap to reset.
pub fn slider_row(
    field: AdjustmentField,
    screen: &EditorScreen,
    state: &Store,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    use AdjustmentField::{HslHue, HslLum, HslSat};
    let value = state.field_value(field);
    let (min, max) = field.range();
    let accent = match field {
        HslHue(channel) | HslSat(channel) | HslLum(channel) => {
            Some(theme::c(channel.accent()))
        }
        _ => None,
    };
    let bar = SliderBar {
        fraction: ((value - min) / (max - min)).clamp(0., 1.),
        accent,
        dragging: matches!(screen.scrub, Scrub::Active { field: f, .. } if f == field),
    };
    let entity = cx.entity();
    let store = screen.store.clone();
    div()
        .id(gpui::SharedString::from(format!("row-{field:?}")))
        .px_4()
        .py(px(SLIDER_GAP / 2.))
        .child(
            slider_track(
                gpui::SharedString::from(format!("slider-{field:?}")),
                bar,
                div().child(field.label()).into_any_element(),
                div().child(field.format(value)).into_any_element(),
                px(SLIDER_TEXT_SIZE),
                *style,
            )
            .h(px(SLIDER_HEIGHT)),
        )
        .on_scroll(move |event: &ScrollEvent, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height());
            let scrubbed = entity.update(cx, |this, cx| {
                this.scrub_step(field, event.touch_phase, delta, cx)
            });
            if scrubbed {
                cx.stop_propagation();
            }
        })
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            if event.click_count == 2 {
                store.update(cx, |s, cx| {
                    s.set_adjustment(field, field.default_value(), cx)
                });
            }
        })
}

pub fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    let (dx, dy) = (f32::from(a.x - b.x), f32::from(a.y - b.y));
    (dx * dx + dy * dy).sqrt()
}

/// An invisible layer that claims touch drags starting on it (GPUI would
/// otherwise recognize a tap or a scroll locked to one axis) and hands every
/// drag step to `on_drag`; the receiver keeps track of the drags it started.
pub fn touch_drag_area(
    on_drag: impl Fn(&TouchDragEvent, &mut Window, &mut App) + 'static,
) -> gpui::Canvas<Hitbox> {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| on_touch_drag(&hitbox, window, on_drag),
    )
}

/// Claim touch drags starting on `hitbox` and pass every drag step to `on_drag`.
pub fn on_touch_drag(
    hitbox: &Hitbox,
    window: &mut Window,
    on_drag: impl Fn(&TouchDragEvent, &mut Window, &mut App) + 'static,
) {
    let area = hitbox.clone();
    window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        if event.phase == TouchPhase::Started {
            if !area.is_hovered(window) {
                return;
            }
            window.prevent_default();
        }
        on_drag(event, window, cx);
    });
}

/// The painted stage, filling its bounds, on desktop's canvas: a finger drags
/// the image (see `EditorScreen::stage_drag`), two fingers pinch it to zoom;
/// trackpad scrolls and pinches (iPad, or the touch UI on a desktop) work as
/// well. Overlay gestures (crop handles and the like) join once the touch UI
/// has tools.
pub fn stage(screen: Entity<EditorScreen>, store: Entity<Store>) -> gpui::Canvas<Hitbox> {
    let sink = store.clone();
    canvas(
        move |bounds, window, cx| {
            let scale = window.scale_factor();
            sink.update(cx, |s, cx| s.set_viewport_bounds(bounds, scale, cx));
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |bounds, hitbox, window, cx| {
            paint_stage(&store, bounds, window, cx);
            let dragged = screen.clone();
            on_touch_drag(&hitbox, window, move |event, _, cx| {
                dragged.update(cx, |this, cx| this.stage_drag(event, cx))
            });
            let (target, area) = (store.clone(), hitbox.clone());
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !area.should_handle_scroll(window) {
                    return;
                }
                let delta = event.delta.pixel_delta(window.line_height());
                target.update(cx, |s, cx| {
                    s.scroll(point(event.position), point(delta), true, false, cx)
                });
            });
            // Two fingers (touch) zoom about their center and pan with it; a
            // trackpad pinch zooms.
            let (pinched, area) = (screen.clone(), hitbox.clone());
            window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !area.should_handle_scroll(window) {
                    return;
                }
                pinched.update(cx, |this, cx| this.stage_pinch(event, cx));
            });
        },
    )
}
