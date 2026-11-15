//! Color picker: a swatch that opens a popover with preset swatches, a
//! saturation / brightness square, a hue bar and a hex field. The state
//! entity keeps the color as HSV (so hue survives greys) and emits
//! `ColorPickerEvent::Change` for every user change; `set_value` does not
//! (and is ignored while the user drags).

use gpui::{
    canvas, div, linear_color_stop, linear_gradient, prelude::*, px, App, Bounds,
    Context, DispatchPhase, ElementId, Entity, EventEmitter, Hsla, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, Rgba, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::popover::Popover;
use gpui_component::{h_flex, v_flex, Sizable};

use crate::views::frame_panel::field_box;
use crate::views::inspector_widgets::interactive_canvas;
use shade_gpui::theme::{radius, Style, FONT_SIZE_SM};

pub const PANEL_WIDTH: f32 = 232.;
pub const SQUARE_HEIGHT: f32 = 150.;
pub const HUE_HEIGHT: f32 = 12.;
pub const HANDLE: f32 = 14.;
pub const PRESETS: [u32; 8] = [
    0xffffff, 0x000000, 0xef4444, 0xf97316, 0xeab308, 0x22c55e, 0x3b82f6, 0xa855f7,
];

pub enum ColorPickerEvent {
    Change(Option<Hsla>),
}

/// The control being dragged, with its bounds at the press.
#[derive(Clone, Copy)]
pub enum PickDrag {
    Square(Bounds<Pixels>),
    Hue(Bounds<Pixels>),
}

pub struct ColorPickerState {
    /// Hue, saturation and value, each 0..=1.
    pub hsv: (f32, f32, f32),
    pub alpha: f32,
    pub hex: Entity<InputState>,
    pub drag: Option<PickDrag>,
    pub _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ColorPickerEvent> for ColorPickerState {}

impl ColorPickerState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hex = cx.new(|cx| InputState::new(window, cx).placeholder("FFFFFF"));
        let subscriptions = vec![cx.subscribe_in(
            &hex,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    return;
                }
                let text = input.read(cx).value();
                let Some(rgb) = parse_hex(&text) else {
                    // Not a color: show the current one again.
                    this.sync_hex(window, cx);
                    return;
                };
                this.hsv = keep_hue(rgb_to_hsv(rgb), this.hsv.0);
                this.changed(window, cx);
            },
        )];
        Self {
            hsv: (0., 0., 1.),
            alpha: 1.,
            hex,
            drag: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn value(&self) -> Option<Hsla> {
        Some(self.color())
    }

    pub fn color(&self) -> Hsla {
        let (r, g, b) = hsv_to_rgb(self.hsv);
        Rgba {
            r,
            g,
            b,
            a: self.alpha,
        }
        .into()
    }

    /// Show `color` without emitting a change. Ignored during a drag: the
    /// owner echoes back colors that lag the pointer, which would pull the
    /// handles back; it syncs again once the drag ends.
    pub fn set_value(
        &mut self,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_some() {
            return;
        }
        let rgba = color.to_rgb();
        self.hsv = keep_hue(rgb_to_hsv((rgba.r, rgba.g, rgba.b)), self.hsv.0);
        self.alpha = rgba.a;
        self.sync_hex(window, cx);
        cx.notify();
    }

    pub fn sync_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = to_hex(hsv_to_rgb(self.hsv));
        self.hex
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    /// A user change: refresh the hex field and tell subscribers.
    pub fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_hex(window, cx);
        cx.emit(ColorPickerEvent::Change(Some(self.color())));
        cx.notify();
    }

    /// Apply the pointer at window position `at` to the dragged control.
    pub fn drag_to(
        &mut self,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag else {
            return;
        };
        let fraction = |bounds: Bounds<Pixels>| {
            (
                ((at.x - bounds.left()) / bounds.size.width).clamp(0., 1.),
                ((at.y - bounds.top()) / bounds.size.height).clamp(0., 1.),
            )
        };
        match drag {
            PickDrag::Square(bounds) => {
                let (x, y) = fraction(bounds);
                self.hsv = (self.hsv.0, x, 1. - y);
            }
            PickDrag::Hue(bounds) => self.hsv.0 = fraction(bounds).0,
        }
        self.changed(window, cx);
    }

    pub fn press(
        &mut self,
        drag: PickDrag,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag = Some(drag);
        self.drag_to(at, window, cx);
    }
}

impl Render for ColorPickerState {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let entity = cx.entity();
        let (h, s, v) = self.hsv;
        let pure_hue: Hsla = {
            let (r, g, b) = hsv_to_rgb((h, 1., 1.));
            Rgba { r, g, b, a: 1. }.into()
        };
        let color = self.color();
        let press = |kind: fn(Bounds<Pixels>) -> PickDrag| {
            let entity = entity.clone();
            Box::new(
                move |event: &gpui::MouseDownEvent,
                      bounds: Bounds<Pixels>,
                      window: &mut Window,
                      cx: &mut App| {
                    entity.update(cx, |this, cx| {
                        this.press(kind(bounds), event.position, window, cx)
                    });
                },
            ) as crate::views::inspector_widgets::OnDown
        };
        let handle = |color: Hsla| {
            div()
                .absolute()
                .size(px(HANDLE))
                .rounded_full()
                .border_2()
                .border_color(gpui::white())
                .bg(color)
                .shadow_md()
        };
        let square =
            div()
                .relative()
                .w_full()
                .h(px(SQUARE_HEIGHT))
                .rounded(radius::MD)
                .bg(pure_hue)
                .child(div().absolute().inset_0().rounded(radius::MD).bg(
                    linear_gradient(
                        90.,
                        linear_color_stop(gpui::white(), 0.),
                        linear_color_stop(gpui::white().opacity(0.), 1.),
                    ),
                ))
                .child(div().absolute().inset_0().rounded(radius::MD).bg(
                    linear_gradient(
                        180.,
                        linear_color_stop(gpui::black().opacity(0.), 0.),
                        linear_color_stop(gpui::black(), 1.),
                    ),
                ))
                .child(
                    interactive_canvas(
                        gpui::CursorStyle::Crosshair,
                        |_, _, _| {},
                        press(PickDrag::Square),
                    )
                    .absolute()
                    .size_full(),
                )
                .child(
                    handle(color.opacity(1.))
                        .left(gpui::relative(s))
                        .top(gpui::relative(1. - v))
                        .ml(px(-HANDLE / 2.))
                        .mt(px(-HANDLE / 2.)),
                );
        let hue_stop = |i: usize| -> Hsla {
            let (r, g, b) = hsv_to_rgb((i as f32 / 6., 1., 1.));
            Rgba { r, g, b, a: 1. }.into()
        };
        let hue_bar = div()
            .relative()
            .w_full()
            .h(px(HUE_HEIGHT))
            .child(h_flex().size_full().children((0..6).map(|i| {
                div()
                    .flex_1()
                    .h_full()
                    .when(i == 0, |d| d.rounded_l_full())
                    .when(i == 5, |d| d.rounded_r_full())
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(hue_stop(i), 0.),
                        linear_color_stop(hue_stop(i + 1), 1.),
                    ))
            })))
            .child(
                interactive_canvas(
                    gpui::CursorStyle::PointingHand,
                    |_, _, _| {},
                    press(PickDrag::Hue),
                )
                .absolute()
                .size_full(),
            )
            .child(
                handle(pure_hue)
                    .left(gpui::relative(h))
                    .top(px((HUE_HEIGHT - HANDLE) / 2.))
                    .ml(px(-HANDLE / 2.)),
            );
        let presets = h_flex().gap(px(6.)).children(PRESETS.map(|hex| {
            let entity = entity.clone();
            let preset = shade_gpui::theme::c(hex);
            div()
                .id(("preset", hex as usize))
                .size(px(20.))
                .rounded(radius::SM)
                .border_1()
                .border_color(style.border_active)
                .bg(preset)
                .cursor_pointer()
                .hover(|d| d.border_color(style.text_muted))
                .on_click(move |_, window, cx| {
                    entity.update(cx, |this, cx| {
                        let rgba = preset.to_rgb();
                        this.hsv =
                            keep_hue(rgb_to_hsv((rgba.r, rgba.g, rgba.b)), this.hsv.0);
                        this.changed(window, cx);
                    })
                })
        }));
        let drag_listener = self.drag.is_some().then(|| {
            let entity = entity.clone();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moved = entity.clone();
                    window.on_mouse_event(
                        move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                moved.update(cx, |this, cx| {
                                    this.drag_to(event.position, window, cx)
                                });
                            }
                        },
                    );
                    let ended = entity.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.button == MouseButton::Left
                        {
                            ended.update(cx, |this, cx| {
                                this.drag = None;
                                cx.notify();
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        v_flex()
            .w(px(PANEL_WIDTH))
            .p(px(12.))
            .gap(px(10.))
            .rounded(radius::LG)
            .border_1()
            .border_color(style.panel_border)
            .bg(style.panel)
            .shadow_lg()
            .children(drag_listener)
            .child(presets)
            .child(square)
            .child(div().py(px(2.)).child(hue_bar))
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .size(px(28.))
                            .flex_shrink_0()
                            .rounded(radius::SM)
                            .border_1()
                            .border_color(style.border_active)
                            .bg(color),
                    )
                    .child(
                        field_box(&style).flex_1().min_w_0().child(
                            Input::new(&self.hex).appearance(false).small().prefix(
                                div()
                                    .text_size(FONT_SIZE_SM)
                                    .text_color(style.text_faint)
                                    .child("#"),
                            ),
                        ),
                    ),
            )
    }
}

/// The swatch that opens the picker.
#[derive(IntoElement)]
pub struct ColorPicker {
    state: Entity<ColorPickerState>,
}

impl ColorPicker {
    pub fn new(state: &Entity<ColorPickerState>) -> Self {
        Self {
            state: state.clone(),
        }
    }
}

impl RenderOnce for ColorPicker {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = cx.global::<Style>();
        let id =
            ElementId::from(("color-picker", self.state.entity_id().as_u64() as usize));
        let color = self.state.read(cx).color();
        let state = self.state.clone();
        Popover::new(id.clone())
            .appearance(false)
            .trigger(
                Button::new(id).ghost().xsmall().child(
                    div()
                        .size(px(16.))
                        .rounded_full()
                        .border_1()
                        .border_color(style.border_active)
                        .bg(color),
                ),
            )
            .content(move |_, _, _| state.clone())
    }
}

pub fn hsv_to_rgb((h, s, v): (f32, f32, f32)) -> (f32, f32, f32) {
    let h = (h.fract() + 1.).fract() * 6.;
    let c = v * s;
    let x = c * (1. - (h % 2. - 1.).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let m = v - c;
    (r + m, g + m, b + m)
}

pub fn rgb_to_hsv((r, g, b): (f32, f32, f32)) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta == 0. {
        0.
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.) / 6.
    } else if max == g {
        ((b - r) / delta + 2.) / 6.
    } else {
        ((r - g) / delta + 4.) / 6.
    };
    let s = if max == 0. { 0. } else { delta / max };
    (h, s, max)
}

/// A grey has no hue of its own; keep the previous one.
pub fn keep_hue((h, s, v): (f32, f32, f32), previous: f32) -> (f32, f32, f32) {
    if s == 0. || v == 0. {
        (previous, s, v)
    } else {
        (h, s, v)
    }
}

pub fn to_hex((r, g, b): (f32, f32, f32)) -> String {
    let byte = |c: f32| (c.clamp(0., 1.) * 255.).round() as u8;
    format!("{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b))
}

pub fn parse_hex(text: &str) -> Option<(f32, f32, f32)> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let channel = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.;
    Some((channel(16), channel(8), channel(0)))
}
