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
use shade_gpui::adjustments::AdjustmentField;
use shade_gpui::canvas::point;
use shade_gpui::stage::paint_stage;
use shade_gpui::store::Store;
use shade_gpui::theme::Style;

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
pub const DRAWER_DETENTS: [f32; 3] = [0., 0.4, 0.75];
pub const ROW_HEIGHT: f32 = 52.;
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
    /// Finger y and drawer height where the handle drag started.
    pub drawer_drag: Option<(f32, f32)>,
    pub drawer_scroll: ScrollHandle,
    pub scrub: Scrub,
    /// Last position of the finger dragging the stage.
    pub stage_drag: Option<Point<Pixels>>,
    /// When and where the last tap on the stage ended, to spot double taps.
    pub last_tap: Option<(Instant, Point<Pixels>)>,
    /// The point between the pinching fingers at the last pinch step.
    pub pinch_center: Option<Point<Pixels>>,
}

impl EditorScreen {
    pub fn new(store: Entity<Store>) -> Self {
        Self {
            store,
            drawer_height: 0.,
            drawer_drag: None,
            drawer_scroll: ScrollHandle::new(),
            scrub: Scrub::Idle,
            stage_drag: None,
            last_tap: None,
            pinch_center: None,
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
    /// detents): the drawer follows it and settles at the nearest detent; a tap
    /// opens a closed drawer halfway and closes an open one.
    pub fn drag_drawer(
        &mut self,
        event: &TouchDragEvent,
        screen_height: f32,
        cx: &mut Context<Self>,
    ) {
        let detents = DRAWER_DETENTS.map(|share| share * screen_height);
        let y = f32::from(event.position.y);
        match event.phase {
            TouchPhase::Started => self.drawer_drag = Some((y, self.drawer_height)),
            TouchPhase::Moved => {
                let Some((start_y, start_height)) = self.drawer_drag else {
                    return;
                };
                self.drawer_height = (start_height + start_y - y).clamp(0., detents[2]);
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let Some((_, start_height)) = self.drawer_drag.take() else {
                    return;
                };
                self.drawer_height = if distance(event.start_position, event.position)
                    < TAP_SLOP
                {
                    if start_height == 0. {
                        detents[1]
                    } else {
                        0.
                    }
                } else {
                    let height = self.drawer_height;
                    detents
                        .into_iter()
                        .min_by(|a, b| (a - height).abs().total_cmp(&(b - height).abs()))
                        .expect("there are detents")
                };
            }
        }
        cx.notify();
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
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::black())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mt(insets.top)
                    .overflow_hidden()
                    .child(stage(cx.entity(), store.clone()).absolute().size_full()),
            )
            .child(back_button(&store, insets.top, insets.left))
            .child(drawer(self, &style, insets.bottom, cx))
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
            drawer.child(adjustments(screen, style, cx))
        })
}

pub fn adjustments(
    screen: &EditorScreen,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    let state = screen.store.read(cx);
    let body =
        match state.adjustment_layer() {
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
                .children(SECTIONS.iter().map(|(title, fields)| {
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_4()
                                .pt_3()
                                .pb_1()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(style.text_muted)
                                .child(title.to_uppercase()),
                        )
                        .children(fields.iter().map(|&field| {
                            slider_row(field, &screen.store, state, style, cx)
                        }))
                }))
                .into_any_element(),
        };
    div()
        .id("adjustments")
        .h(px(screen.drawer_height))
        .overflow_y_scroll()
        .track_scroll(&screen.drawer_scroll)
        .child(body)
}

/// Label and value over a bar showing where the value sits in its range.
/// Pan sideways to scrub, double tap to reset.
pub fn slider_row(
    field: AdjustmentField,
    store: &Entity<Store>,
    state: &Store,
    style: &Style,
    cx: &Context<EditorScreen>,
) -> impl IntoElement {
    let value = state.field_value(field);
    let (min, max) = field.range();
    let fraction = ((value - min) / (max - min)).clamp(0., 1.);
    let active = value != field.default_value();
    let entity = cx.entity();
    let store = store.clone();
    div()
        .id(field.label())
        .h(px(ROW_HEIGHT))
        .px_4()
        .flex()
        .flex_col()
        .justify_center()
        .gap_2()
        .child(
            div().flex().justify_between().child(field.label()).child(
                div()
                    .text_color(if active { style.text } else { style.text_muted })
                    .child(field.format(value)),
            ),
        )
        .child(
            div()
                .h(px(4.))
                .w_full()
                .rounded_full()
                .bg(style.slider_track)
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(fraction))
                        .rounded_full()
                        .bg(style.text_muted),
                ),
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
