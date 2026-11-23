//! Inspector sections for the image layer (port of `ArtboardPanel` and
//! `ImageTransformPanel` in `Inspector.tsx`, crop/transform parts): output
//! frame fields, reset, and the layer transform fields. The crop aspect preset
//! lives in the crop tool's settings pill. Fields commit on Enter or blur.

use gpui::{
    div, prelude::*, px, Context, Entity, Focusable as _, SharedString, Subscription,
    Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Sizable};
use shade_gpui::canvas_math::layer_transform::ImageTransform;
use shade_lib::geometry::Rect;

use shade_gpui::store::Store;
use shade_gpui::theme::{Style, FONT_SIZE_SM};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PanelField {
    FrameX,
    FrameY,
    FrameWidth,
    FrameHeight,
    PositionX,
    PositionY,
    ScaleX,
    ScaleY,
    Rotation,
}

impl PanelField {
    pub const ALL: [Self; 9] = [
        Self::FrameX,
        Self::FrameY,
        Self::FrameWidth,
        Self::FrameHeight,
        Self::PositionX,
        Self::PositionY,
        Self::ScaleX,
        Self::ScaleY,
        Self::Rotation,
    ];

    /// Short label shown inside the field.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::FrameX | Self::PositionX => "X",
            Self::FrameY | Self::PositionY => "Y",
            Self::FrameWidth | Self::ScaleX => "W",
            Self::FrameHeight | Self::ScaleY => "H",
            Self::Rotation => "°",
        }
    }

    pub fn is_frame(self) -> bool {
        matches!(
            self,
            Self::FrameX | Self::FrameY | Self::FrameWidth | Self::FrameHeight
        )
    }

    /// Current value shown in the field (rotation in degrees).
    pub fn value(self, store: &Store) -> Option<f64> {
        if self.is_frame() {
            let frame = store.committed_frame()?;
            return Some(match self {
                Self::FrameX => frame.x,
                Self::FrameY => frame.y,
                Self::FrameWidth => frame.width,
                _ => frame.height,
            });
        }
        let (_, t) = store.transform_target()?;
        Some(match self {
            Self::PositionX => t.tx,
            Self::PositionY => t.ty,
            Self::ScaleX => t.scale_x,
            Self::ScaleY => t.scale_y,
            _ => (t.rotation.to_degrees() * 10.0).round() / 10.0,
        })
    }

    pub fn format(self, value: f64) -> SharedString {
        match self {
            Self::ScaleX | Self::ScaleY => format!("{value:.2}").into(),
            Self::Rotation => format!("{value:.1}").into(),
            _ => format!("{value:.0}").into(),
        }
    }

    /// Commit `value` typed into this field.
    pub fn commit(self, store: &mut Store, value: f64, cx: &mut Context<Store>) {
        if self.is_frame() {
            let Some(frame) = store.committed_frame() else {
                return;
            };
            let frame = match self {
                Self::FrameX => Rect { x: value, ..frame },
                Self::FrameY => Rect { y: value, ..frame },
                Self::FrameWidth => Rect {
                    width: value,
                    ..frame
                },
                _ => Rect {
                    height: value,
                    ..frame
                },
            };
            store.set_frame(frame, cx);
            return;
        }
        let Some((idx, t)) = store.transform_target() else {
            return;
        };
        let next = match self {
            Self::PositionX => ImageTransform { tx: value, ..t },
            Self::PositionY => ImageTransform { ty: value, ..t },
            Self::ScaleX => ImageTransform {
                scale_x: value,
                ..t
            },
            Self::ScaleY => ImageTransform {
                scale_y: value,
                ..t
            },
            _ => ImageTransform {
                rotation: value.to_radians(),
                ..t
            },
        };
        if next != t {
            store.set_image_transform(idx, next, cx);
        }
    }
}

pub struct FramePanel {
    pub store: Entity<Store>,
    pub fields: Vec<(PanelField, Entity<InputState>)>,
    pub _subscriptions: Vec<Subscription>,
}

impl FramePanel {
    pub fn new(
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let fields = PanelField::ALL
            .into_iter()
            .map(|field| {
                let input = cx.new(|cx| InputState::new(window, cx));
                let target = store.clone();
                subscriptions.push(cx.subscribe(
                    &input,
                    move |_, input, event: &InputEvent, cx| {
                        if !matches!(
                            event,
                            InputEvent::PressEnter { .. } | InputEvent::Blur
                        ) {
                            return;
                        }
                        let text = input.read(cx).value();
                        let Ok(value) = text.trim().parse::<f64>() else {
                            return;
                        };
                        if value.is_finite() {
                            target.update(cx, |s, cx| field.commit(s, value, cx));
                        }
                    },
                ));
                (field, input)
            })
            .collect();
        subscriptions.push(cx.observe_in(
            &store,
            window,
            |this: &mut Self, _, window, cx| {
                this.sync_fields(window, cx);
                cx.notify();
            },
        ));
        Self {
            store,
            fields,
            _subscriptions: subscriptions,
        }
    }

    /// Show the store's values in every field that is not being edited.
    pub fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (field, input) in &self.fields {
            let Some(value) = field.value(self.store.read(cx)) else {
                continue;
            };
            let text = field.format(value);
            let editing = input.read(cx).focus_handle(cx).is_focused(window);
            if !editing && input.read(cx).value() != text {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
    }

    /// Filled field with its short label inside.
    pub fn field(&self, field: PanelField, style: &Style) -> impl IntoElement {
        let (_, input) = self
            .fields
            .iter()
            .find(|(f, _)| *f == field)
            .expect("every panel field has an input");
        field_box(style).flex_1().min_w_0().child(
            Input::new(input).appearance(false).small().prefix(
                div()
                    .w(px(14.))
                    .text_color(style.text_faint)
                    .child(field.prefix()),
            ),
        )
    }
}

/// Rounded filled box of an inspector field (28px, subtle fill, hover).
pub fn field_box(style: &Style) -> gpui::Div {
    let style = *style;
    div()
        .h(px(28.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(style.slider_track)
        .hover(move |s| s.bg(style.slider_track_hover))
}

/// A borderless select in a field box. The select fills its parent's height
/// but draws at its own; an auto-height wrapper lets the box center it, and
/// the select brings its own side padding.
pub fn select_box(select: impl IntoElement, style: &Style) -> gpui::Div {
    field_box(style)
        .px(px(0.))
        .child(div().w_full().child(select))
}

/// Small label above a group of fields.
pub fn group_label(label: &'static str, style: &Style) -> impl IntoElement {
    div()
        .pt(px(4.))
        .text_size(FONT_SIZE_SM)
        .text_color(style.text_muted)
        .child(label)
}

impl Render for FramePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let state = self.store.read(cx);
        let Some(frame) = state.committed_frame() else {
            return div();
        };
        let target = self.store.clone();
        let pair = |a: PanelField, b: PanelField| {
            h_flex()
                .gap(px(6.))
                .child(self.field(a, &style))
                .child(self.field(b, &style))
        };
        let size = format!("{} × {}", frame.width, frame.height);
        v_flex()
            .gap(px(6.))
            .child(
                h_flex()
                    .justify_between()
                    .child(group_label("Frame", &style))
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .child(
                                div()
                                    .pt(px(4.))
                                    .text_size(FONT_SIZE_SM)
                                    .text_color(style.text_faint)
                                    .child(size),
                            )
                            .child(
                                Button::new("frame-reset")
                                    .ghost()
                                    .small()
                                    .label("Reset")
                                    .tooltip("Reset the frame to the image")
                                    .on_click(move |_, _, cx| {
                                        target.update(cx, |s, cx| s.reset_frame(cx))
                                    }),
                            ),
                    ),
            )
            .child(pair(PanelField::FrameX, PanelField::FrameY))
            .child(pair(PanelField::FrameWidth, PanelField::FrameHeight))
            .child(group_label("Position", &style))
            .child(pair(PanelField::PositionX, PanelField::PositionY))
            .child(group_label("Scale", &style))
            .child(pair(PanelField::ScaleX, PanelField::ScaleY))
            .child(group_label("Rotation", &style))
            .child(h_flex().child(self.field(PanelField::Rotation, &style)))
    }
}
