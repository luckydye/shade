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
//!
//! The crop button switches the stage to the crop tool: a finger on a frame
//! handle resizes the frame, in the band around it turns the image; the
//! drawer holds the aspect presets, quarter turns, flips and straighten.

use std::time::{Duration, Instant};

use crate::press::round_press_highlight;
use gpui::{
    canvas, div, prelude::*, px, App, Bounds, Context, DispatchPhase, ElementId, Entity,
    Hitbox, HitboxBehavior, Hsla, Modifiers, MouseButton, PinchEvent, Pixels, Point,
    ScrollEvent, ScrollHandle, ScrollSource, SharedString, SpringConfig, SpringState,
    TouchDragEvent, TouchPhase, Window,
};
use gpui_component::button::Button;
use gpui_component::{Icon, IconName};
use libshade::crop::CROP_ASPECT_RATIO_OPTIONS;
use libshade::curve::{is_endpoint_point, ControlPoint};
use shade_gpui::adjustments::{AdjustmentField, ColorZone, CurveKind, HslChannel};
use shade_gpui::canvas::{point, pointer, Tool, STRAIGHTEN_MAX};
use shade_gpui::icons::{
    ICON_CROP, ICON_FLIP_HORIZONTAL, ICON_FLIP_VERTICAL, ICON_RESET, ICON_ROTATE_CCW,
    ICON_ROTATE_CW,
};
use shade_gpui::inspector_state::color_wheel_image;
use shade_gpui::overlays::Pointer;
use shade_gpui::stage::paint_stage;
use shade_gpui::store::Store;
use shade_gpui::theme::{self, radius, Style};
use shade_gpui::widgets::{
    curve_point_at, dragged_curve_point, new_curve_point, paint_color_wheel, paint_curve,
    slider_track, ColorWheelGeometry, ColorWheelView, CurveView, SliderBar,
    CURVE_WELL_PADDING,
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
/// Height of the tone curve in the drawer (it spans the drawer's width), and
/// how far from a point a finger still picks it up.
pub const MOBILE_CURVE_HEIGHT: f32 = 240.;
pub const CURVE_TOUCH_RADIUS: f32 = 24.;
/// Side of the crop button and of the crop action buttons.
pub const CROP_BUTTON_SIZE: f32 = 40.;
pub const DRAWER_DETENTS: [f32; 3] = [0., 0.4, 0.75];
/// The spring the drawer settles on after a release or tap: a little
/// bouncy, so a flick overshoots and swings back. The spring is at rest when
/// within half a pixel of its height.
pub const DRAWER_SPRING: SpringConfig = SpringConfig::new(380., 30., 1.);
pub const DRAWER_SPRING_EPSILON: f32 = 0.5;
/// A released drawer starts at most this fast, in pixels per second.
pub const DRAWER_MAX_VELOCITY: f32 = 4000.;
/// Resistance of a drawer pulled past its range (UIKit's rubber band
/// coefficient): lower is stiffer.
pub const DRAWER_RUBBER_BAND: f32 = 0.55;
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

/// What a drawer slider edits.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SliderField {
    Adjustment(AdjustmentField),
    /// The crop tool's straighten angle, in degrees.
    Straighten,
}

impl SliderField {
    pub fn label(self) -> &'static str {
        match self {
            Self::Adjustment(field) => field.label(),
            Self::Straighten => "Straighten",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Adjustment(field) => field.range(),
            Self::Straighten => {
                let max = STRAIGHTEN_MAX.to_degrees() as f32;
                (-max, max)
            }
        }
    }

    pub fn default_value(self) -> f32 {
        match self {
            Self::Adjustment(field) => field.default_value(),
            Self::Straighten => 0.,
        }
    }

    pub fn value(self, store: &Store) -> f32 {
        match self {
            Self::Adjustment(field) => store.field_value(field),
            Self::Straighten => store
                .crop_straighten()
                .expect("the straighten slider needs an image layer")
                .to_degrees() as f32,
        }
    }

    pub fn format(self, value: f32) -> SharedString {
        match self {
            Self::Adjustment(field) => field.format(value),
            Self::Straighten => format!("{value:.1}°").into(),
        }
    }

    /// `raw` clamped to the range and rounded to the field's step.
    pub fn stepped(self, raw: f32) -> f32 {
        match self {
            Self::Adjustment(field) => field.stepped(raw),
            Self::Straighten => {
                let (min, max) = self.range();
                ((raw * 10.).round() / 10.).clamp(min, max)
            }
        }
    }

    pub fn set(self, store: &mut Store, value: f32, cx: &mut Context<Store>) {
        match self {
            Self::Adjustment(field) => store.set_adjustment(field, value, cx),
            Self::Straighten => {
                store.set_crop_straighten(f64::from(value).to_radians(), cx)
            }
        }
    }
}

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
    Active { field: SliderField, raw: f32 },
}

pub struct EditorScreen {
    pub store: Entity<Store>,
    /// Height of the drawer's content (0 when only the handle shows).
    pub drawer_height: f32,
    /// The finger on the drawer's handle.
    pub drawer_drag: Option<DrawerDrag>,
    /// The drawer springing to a height after a release or tap.
    pub drawer_settle: Option<DrawerSpring>,
    /// A pan in the content pulling the drawer.
    pub drawer_pull: Option<DrawerPull>,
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
    /// A finger moving a tone curve point.
    pub curve_drag: Option<CurveDrag>,
    /// When a curve point was last tapped, to spot double taps (which remove
    /// it, or reset an endpoint).
    pub curve_last_tap: Option<Instant>,
}

/// A finger on the tone curve: the point it came down on, or a new one
/// where it came down, moves by the finger's travel.
#[derive(Clone, Debug)]
pub struct CurveDrag {
    /// The curve's points without the dragged one.
    pub others: Vec<ControlPoint>,
    /// The dragged point where the finger came down.
    pub start: ControlPoint,
    pub current: ControlPoint,
    /// Whether the finger came down on an existing point (else it added one).
    pub hit: bool,
    /// Whether it moved past the tap slop (else it is a tap).
    pub moved: bool,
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

/// A pan in the drawer's content that pulls the drawer rather than scrolling.
#[derive(Clone, Copy, Debug)]
pub enum DrawerPull {
    /// The finger is down; `y` is where it is.
    Pulling { y: f32 },
    /// Released: the pan's momentum is still arriving, and is dropped.
    Coasting,
}

/// The drawer springing to `target`: its speed (upward, pixels per second)
/// and when it last stepped.
#[derive(Clone, Copy, Debug)]
pub struct DrawerSpring {
    pub target: f32,
    pub velocity: f32,
    pub last: Instant,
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
            drawer_pull: None,
            drawer_scroll: ScrollHandle::new(),
            scrub: Scrub::Idle,
            stage_drag: None,
            last_tap: None,
            pinch_center: None,
            wheel_zone: ColorZone::Gamma,
            wheel_drag: None,
            wheel_last_tap: None,
            hsl_channel: HslChannel::Red,
            curve_drag: None,
            curve_last_tap: None,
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
    /// With the crop tool, a drag the frame overlay claims resizes the frame
    /// or turns the image instead.
    pub fn stage_drag(&mut self, event: &TouchDragEvent, cx: &mut Context<Self>) {
        if self.store.read(cx).canvas.gesture.is_some() {
            self.store.update(cx, |s, cx| {
                let p = touch_pointer(s, event.position);
                match event.phase {
                    TouchPhase::Started | TouchPhase::Moved => s.pointer_move(p, cx),
                    TouchPhase::Ended | TouchPhase::Cancelled => s.pointer_up(p, cx),
                }
            });
            return;
        }
        match event.phase {
            TouchPhase::Started => {
                let claimed = self.store.update(cx, |s, cx| {
                    let p = touch_pointer(s, event.position);
                    s.canvas.tool == Tool::Crop && s.overlay_pointer_down(p, cx)
                });
                if !claimed {
                    self.stage_drag = Some(event.position);
                }
            }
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
    /// closes an open one. It never grows taller than its content.
    pub fn drag_drawer(
        &mut self,
        phase: TouchPhase,
        y: f32,
        screen_height: f32,
        cx: &mut Context<Self>,
    ) {
        let content = self.drawer_content_height().unwrap_or(f32::INFINITY);
        let detents = DRAWER_DETENTS.map(|share| (share * screen_height).min(content));
        let now = Instant::now();
        match phase {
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
                    let raw = drag.start_height + drag.start_y - y;
                    self.drawer_height = rubber_band(raw, detents[2], screen_height);
                }
            }
            TouchPhase::Ended => {
                let Some(drag) = self.drawer_drag.take() else {
                    return;
                };
                // A finger that rested before lifting does not flick.
                let velocity = match drag.moved && now - drag.last.1 < DRAWER_FLICK {
                    true => drag.velocity,
                    false => 0.,
                };
                let target = match drag.moved {
                    // A tap opens a closed drawer halfway and closes an open one.
                    false if drag.start_height <= 0. => detents[1],
                    false => 0.,
                    // Where the drawer would coast to, so a flick reaches the
                    // next height in its direction.
                    true => {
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
                self.settle_drawer(
                    target,
                    velocity.clamp(-DRAWER_MAX_VELOCITY, DRAWER_MAX_VELOCITY),
                );
            }
            // Taken from the handle (a second finger, the system): back to
            // where it was.
            TouchPhase::Cancelled => {
                let Some(drag) = self.drawer_drag.take() else {
                    return;
                };
                self.settle_drawer(drag.start_height, 0.);
            }
        }
        cx.notify();
    }

    /// A pan step over the drawer (`inside` it when it started); returns
    /// whether it pulled the drawer (and so must not scroll its content). A
    /// downward pan starting with the content scrolled to its top pulls the
    /// drawer, as a sheet does; the pan's momentum after the release is
    /// dropped.
    pub fn drawer_pan(
        &mut self,
        event: &ScrollEvent,
        inside: bool,
        delta: Point<Pixels>,
        screen_height: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let dy = f32::from(delta.y);
        match (event.touch_phase, self.drawer_pull) {
            (TouchPhase::Started, _) => {
                self.drawer_pull = None;
                let at_top = self.drawer_scroll.offset().y >= px(0.);
                if event.source != ScrollSource::Touch || !inside || !at_top || dy <= 0. {
                    return false;
                }
                let y = f32::from(event.position.y);
                self.drag_drawer(TouchPhase::Started, y, screen_height, cx);
                self.drag_drawer(TouchPhase::Moved, y + dy, screen_height, cx);
                self.drawer_pull = Some(DrawerPull::Pulling { y: y + dy });
                true
            }
            (_, None) => false,
            (phase, Some(DrawerPull::Pulling { y })) => {
                let y = y + dy;
                self.drag_drawer(phase, y, screen_height, cx);
                self.drawer_pull = Some(match phase {
                    TouchPhase::Moved => DrawerPull::Pulling { y },
                    _ => DrawerPull::Coasting,
                });
                true
            }
            (phase, Some(DrawerPull::Coasting)) => {
                if phase != TouchPhase::Moved {
                    self.drawer_pull = None;
                }
                true
            }
        }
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

    /// A step of a finger on the tone curve in `bounds`: it picks up the point
    /// it came down on, or adds one there, and moves it by its travel; a
    /// double tap on a point removes it (an endpoint goes back to its corner).
    pub fn drag_curve(
        &mut self,
        event: &TouchDragEvent,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let kind = CurveKind::Tone;
        match event.phase {
            TouchPhase::Started => {
                let (_, values) = self
                    .store
                    .read(cx)
                    .adjustment_layer()
                    .expect("the tone curve needs an adjustment layer");
                let mut others = kind.points(values);
                let hit = curve_point_at(
                    kind,
                    &others,
                    event.position,
                    bounds,
                    CURVE_TOUCH_RADIUS,
                );
                let start = match hit {
                    Some(index) => others.remove(index),
                    None => new_curve_point(kind, event.position, bounds),
                };
                self.store.update(cx, |s, cx| {
                    s.begin_live_edits();
                    if hit.is_none() {
                        s.set_curve(kind, [others.as_slice(), &[start]].concat(), cx);
                    }
                });
                self.curve_drag = Some(CurveDrag {
                    others,
                    start,
                    current: start,
                    hit: hit.is_some(),
                    moved: false,
                });
            }
            TouchPhase::Moved => {
                let Some(drag) = &mut self.curve_drag else {
                    return;
                };
                drag.moved |= distance(event.start_position, event.position) >= TAP_SLOP;
                if !drag.moved {
                    return;
                }
                drag.current = dragged_curve_point(
                    kind,
                    drag.start,
                    event.position - event.start_position,
                    bounds.size,
                );
                let points = [drag.others.as_slice(), &[drag.current]].concat();
                self.store.update(cx, |s, cx| {
                    s.set_curve(kind, points, cx);
                    s.defer_final_preview(cx);
                });
            }
            TouchPhase::Ended => {
                let Some(drag) = self.curve_drag.take() else {
                    return;
                };
                let now = Instant::now();
                let double = !drag.moved
                    && drag.hit
                    && self
                        .curve_last_tap
                        .take()
                        .is_some_and(|at| now - at <= DOUBLE_TAP_INTERVAL);
                self.curve_last_tap = (!drag.moved && drag.hit && !double).then_some(now);
                self.store.update(cx, |s, cx| {
                    if double {
                        let mut points = drag.others;
                        if is_endpoint_point(drag.start) {
                            points.push(ControlPoint {
                                y: kind.endpoint_reset_y(drag.start),
                                ..drag.start
                            });
                        }
                        s.set_curve(kind, points, cx);
                    }
                    s.end_live_edits();
                });
            }
            // Taken away (a second finger, the system): the curve goes back.
            TouchPhase::Cancelled => {
                let Some(drag) = self.curve_drag.take() else {
                    return;
                };
                let mut points = drag.others;
                if drag.hit {
                    points.push(drag.start);
                }
                self.store.update(cx, |s, cx| {
                    s.set_curve(kind, points, cx);
                    s.end_live_edits();
                });
            }
        }
        cx.notify();
    }

    /// Height of the drawer's content as last laid out; unknown until the
    /// drawer has been open.
    pub fn drawer_content_height(&self) -> Option<f32> {
        self.drawer_scroll
            .bounds_for_item(0)
            .map(|bounds| f32::from(bounds.size.height))
    }

    /// The content height when the drawer rests or eases past it (outside
    /// a drag).
    pub fn drawer_overflow(&self) -> Option<f32> {
        if self.drawer_drag.is_some() {
            return None;
        }
        let content = self.drawer_content_height()?;
        let target = match self.drawer_settle {
            Some(spring) => spring.target,
            None => self.drawer_height,
        };
        (target > content).then_some(content)
    }

    /// Keep the drawer no taller than its content (which changes with the
    /// tool and sections): a drawer resting or easing past it eases down to it.
    pub fn fit_drawer_to_content(&mut self) {
        if let Some(content) = self.drawer_overflow() {
            let velocity = self.drawer_settle.map_or(0., |spring| spring.velocity);
            self.settle_drawer(content, velocity);
        }
    }

    /// Ease the drawer from its current height to `target`.
    pub fn settle_drawer(&mut self, target: f32, velocity: f32) {
        self.drawer_settle = Some(DrawerSpring {
            target,
            velocity,
            last: Instant::now(),
        });
    }

    /// Advance the drawer's spring to now; returns whether it still moves.
    pub fn step_drawer(&mut self) -> bool {
        let Some(spring) = &mut self.drawer_settle else {
            return false;
        };
        let now = Instant::now();
        let state = DRAWER_SPRING.step(
            SpringState {
                position: self.drawer_height,
                velocity: spring.velocity,
            },
            spring.target,
            (now - spring.last).as_secs_f32(),
        );
        spring.velocity = state.velocity;
        spring.last = now;
        self.drawer_height = state.position;
        if DRAWER_SPRING.is_settled(state, spring.target, DRAWER_SPRING_EPSILON) {
            self.drawer_height = spring.target;
            self.drawer_settle = None;
            return false;
        }
        true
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
        field: SliderField,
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
                        raw: field.value(self.store.read(cx)),
                    }
                }
                false => Scrub::Scrolling,
            };
        }
        let scrubbing = matches!(self.scrub, Scrub::Active { .. });
        if let Scrub::Active { field, raw } = &mut self.scrub {
            let (min, max) = field.range();
            *raw = (*raw + dx / SCRUB_TRAVEL * (max - min)).clamp(min, max);
            let (field, value) = (*field, field.stepped(*raw));
            self.store.update(cx, |s, cx| {
                field.set(s, value, cx);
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
        // Wide screens (iPad) put the adjustments in a panel on the right, as
        // on desktop; narrower ones in the drawer.
        let wide = window.viewport_size().width >= px(SIDE_PANEL_MIN_WIDTH);
        if !wide {
            self.fit_drawer_to_content();
        }
        if self.drawer_settle.is_some() {
            match self.step_drawer() {
                true => window.request_animation_frame(),
                // Settled: observers (the root view unfreezing the preview)
                // see it.
                false => cx.notify(),
            }
        }
        let stage_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .mt(insets.top)
            .when(wide, |area| area.mb(insets.bottom).ml(insets.left))
            .overflow_hidden()
            .child(stage(cx.entity(), store.clone()).absolute().size_full())
            .child(crop_button(
                &store,
                store.read(cx).canvas.tool == Tool::Crop,
            ));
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
        .child(round_press_highlight("back"))
        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.show_library(cx)))
}

/// Floating at the stage's top right: switches the crop tool on and off.
pub fn crop_button(store: &Entity<Store>, active: bool) -> impl IntoElement {
    let store = store.clone();
    div()
        .id("crop")
        .absolute()
        .top(px(8.))
        .right(px(12.))
        .size(px(CROP_BUTTON_SIZE))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(match active {
            true => theme::c(theme::ACCENT),
            false => gpui::white().opacity(0.18),
        })
        // Its touches must not reach the stage below, which claims them as drags.
        .occlude()
        .child(Icon::default().data(ICON_CROP).text_color(gpui::white()))
        .child(round_press_highlight("crop"))
        .on_click(move |_, _, cx| {
            store.update(cx, |s, cx| {
                let tool = match active {
                    true => Tool::Select,
                    false => Tool::Crop,
                };
                s.set_tool(tool, cx)
            })
        })
}

pub fn drawer(
    screen: &EditorScreen,
    style: &Style,
    bottom_inset: Pixels,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    let (entity, pan_target) = (cx.entity(), cx.entity());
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
                let y = f32::from(event.position.y);
                entity.update(cx, |this, cx| {
                    this.drag_drawer(event.phase, y, screen_height, cx)
                });
            })
            .absolute()
            .size_full(),
        );
    div()
        .flex_none()
        .pb(bottom_inset)
        // Pulled (or springing) below closed, it slides down off the screen.
        .mb(px(screen.drawer_height.min(0.)))
        .rounded_t(px(16.))
        .bg(style.panel)
        .child(handle)
        .when(screen.drawer_height > 0., |drawer| {
            drawer.child(adjustments(screen, style, cx).h(px(screen.drawer_height)))
        })
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    // The content is measured in layout, after render: once
                    // it is shorter than the drawer, render again to fit it.
                    if pan_target.read(cx).drawer_overflow().is_some() {
                        pan_target.update(cx, |_, cx| cx.notify());
                    }
                    // Before the content scrolls, a pan may pull the drawer.
                    window.on_mouse_event(
                        move |event: &ScrollEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            let inside = bounds.contains(&event.position);
                            let delta = event.delta.pixel_delta(window.line_height());
                            let screen_height = f32::from(window.viewport_size().height);
                            let pulled = pan_target.update(cx, |this, cx| {
                                this.drawer_pan(event, inside, delta, screen_height, cx)
                            });
                            if pulled {
                                cx.stop_propagation();
                            }
                        },
                    );
                },
            )
            .absolute()
            .size_full(),
        )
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
        _ if state.canvas.tool == Tool::Crop => {
            crop_controls(screen, state, style, cx).into_any_element()
        }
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
                    .children(fields.iter().map(|&field| {
                        slider_row(
                            SliderField::Adjustment(field),
                            screen,
                            state,
                            style,
                            cx,
                        )
                    }))
                    .into_any_element();
                // The tone curve follows the light sliders, the wheels and
                // HSL the color sliders, as on desktop.
                let extra = match *title {
                    "Light" => {
                        vec![tone_curve(screen, state, style, cx).into_any_element()]
                    }
                    "Color" => vec![
                        color_wheels(screen, state, style, cx).into_any_element(),
                        hsl(screen, state, style, cx).into_any_element(),
                    ],
                    _ => Vec::new(),
                };
                std::iter::once(section).chain(extra)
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
        dragging: screen.wheel_drag.is_some(),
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
            chip(
                ("wheel-zone", index),
                option.label(),
                option == zone,
                style.text,
                style,
                move |cx| {
                    entity.update(cx, |this, cx| {
                        this.wheel_zone = option;
                        cx.notify();
                    })
                },
            )
        });
    div()
        .flex()
        .flex_col()
        .child(section_title("Color Wheels", style))
        .child(div().py_1().flex().justify_center().gap_1().children(zones))
        .child(div().py_2().flex().justify_center().child(wheel))
        .children([WheelExposure(zone), WheelSaturation(zone)].map(|field| {
            slider_row(SliderField::Adjustment(field), screen, state, style, cx)
        }))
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
        chip(
            ("hsl-channel", option.index()),
            option.label(),
            option == channel,
            theme::c(option.accent()),
            style,
            move |cx| {
                entity.update(cx, |this, cx| {
                    this.hsl_channel = option;
                    cx.notify();
                })
            },
        )
    });
    div()
        .flex()
        .flex_col()
        .child(section_title("HSL", style))
        .child(div().py_1().flex().justify_center().gap_1().children(tabs))
        .children(
            [HslHue(channel), HslSat(channel), HslLum(channel)].map(|field| {
                slider_row(SliderField::Adjustment(field), screen, state, style, cx)
            }),
        )
}

/// Desktop's bar slider at touch height: label inside on the left, value on
/// the right, filled up to where the value sits in its range. Pan sideways
/// to scrub, double tap to reset.
pub fn slider_row(
    field: SliderField,
    screen: &EditorScreen,
    state: &Store,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    use AdjustmentField::{HslHue, HslLum, HslSat};
    let value = field.value(state);
    let (min, max) = field.range();
    let accent = match field {
        SliderField::Adjustment(HslHue(channel) | HslSat(channel) | HslLum(channel)) => {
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
                store.update(cx, |s, cx| field.set(s, field.default_value(), cx));
            }
        })
}

/// A pill to pick one of a few options; the selected one shows in `color`.
pub fn chip(
    id: impl Into<ElementId>,
    label: &'static str,
    selected: bool,
    color: Hsla,
    style: &Style,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let id = id.into();
    div()
        .id(id.clone())
        .px_4()
        .h(px(WHEEL_ZONE_HEIGHT))
        .rounded_full()
        .flex()
        .items_center()
        .text_sm()
        .text_color(match selected {
            true => color,
            false => style.text_muted,
        })
        .when(selected, |chip| chip.bg(color.opacity(0.15)))
        .active(|chip| chip.bg(gpui::white().opacity(0.1)))
        .child(label)
        .child(round_press_highlight(id))
        .on_click(move |_, _, cx| on_click(cx))
}

/// Desktop's tone curve across the drawer: drag a point, or anywhere else to
/// add one; double tap a point to remove it.
pub fn tone_curve(
    screen: &EditorScreen,
    state: &Store,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    let kind = CurveKind::Tone;
    let (_, values) = state
        .adjustment_layer()
        .expect("the tone curve needs an adjustment layer");
    let view = CurveView {
        kind,
        points: kind.points(values),
        histogram: None,
        tone_sample: None,
        dragging: screen.curve_drag.as_ref().map(|drag| drag.current),
    };
    let (entity, style_copy) = (cx.entity(), *style);
    let curve = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            let bounds = bounds.inset(CURVE_WELL_PADDING);
            paint_curve(bounds, &view, style_copy, window);
            on_touch_drag(&hitbox, window, move |event, _, cx| {
                entity.update(cx, |this, cx| this.drag_curve(event, bounds, cx))
            });
        },
    )
    .size_full();
    div()
        .flex()
        .flex_col()
        .child(section_title(kind.label(), style))
        .child(
            div().px_4().py_2().child(
                div()
                    .bg(style.well)
                    .rounded(radius::SM)
                    .w_full()
                    .h(px(MOBILE_CURVE_HEIGHT))
                    .child(curve),
            ),
        )
}

/// The crop tool's settings: aspect presets, quarter turns, flips, a reset
/// and the straighten slider.
pub fn crop_controls(
    screen: &EditorScreen,
    state: &Store,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    let current = state.canvas.crop_aspect;
    let aspects = CROP_ASPECT_RATIO_OPTIONS.into_iter().enumerate().map(
        |(index, (preset, label))| {
            let store = screen.store.clone();
            chip(
                ("crop-aspect", index),
                label,
                preset == current,
                style.text,
                style,
                move |cx| store.update(cx, |s, cx| s.set_crop_aspect(preset, cx)),
            )
        },
    );
    let action = |id: &'static str,
                  icon: &'static [u8],
                  apply: fn(&mut Store, &mut Context<Store>)| {
        let store = screen.store.clone();
        div()
            .id(id)
            .size(px(CROP_BUTTON_SIZE))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .active(|button| button.bg(gpui::white().opacity(0.1)))
            .child(Icon::default().data(icon).text_color(style.text))
            .child(round_press_highlight(id))
            .on_click(move |_, _, cx| store.update(cx, apply))
    };
    div()
        .flex()
        .flex_col()
        .child(section_title("Aspect Ratio", style))
        .child(
            div()
                .px_4()
                .py_1()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(aspects),
        )
        .child(section_title("Orientation", style))
        .child(
            div()
                .px_4()
                .py_1()
                .flex()
                .justify_between()
                .child(action("crop-rotate-ccw", ICON_ROTATE_CCW, |s, cx| {
                    s.rotate_crop_quarter(false, cx)
                }))
                .child(action("crop-rotate-cw", ICON_ROTATE_CW, |s, cx| {
                    s.rotate_crop_quarter(true, cx)
                }))
                .child(action("crop-flip-h", ICON_FLIP_HORIZONTAL, |s, cx| {
                    s.flip_crop(true, cx)
                }))
                .child(action("crop-flip-v", ICON_FLIP_VERTICAL, |s, cx| {
                    s.flip_crop(false, cx)
                }))
                .child(action("crop-reset", ICON_RESET, |s, cx| s.reset_frame(cx))),
        )
        .child(slider_row(
            SliderField::Straighten,
            screen,
            state,
            style,
            cx,
        ))
}

/// A finger at `position` (window pixels) as an overlay pointer.
pub fn touch_pointer(store: &Store, position: Point<Pixels>) -> Pointer {
    Pointer {
        touch: true,
        ..pointer(store, position, MouseButton::Left, Modifiers::default(), 1)
    }
}

/// `raw` with the part past `0..=max` resisting more the further it goes
/// (UIKit's rubber band, relative to `dimension`).
pub fn rubber_band(raw: f32, max: f32, dimension: f32) -> f32 {
    let damped =
        |over: f32| (1. - 1. / (over * DRAWER_RUBBER_BAND / dimension + 1.)) * dimension;
    match raw {
        raw if raw < 0. => -damped(-raw),
        raw if raw > max => max + damped(raw - max),
        raw => raw,
    }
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
/// well; with the crop tool a finger on the frame drives it.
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
