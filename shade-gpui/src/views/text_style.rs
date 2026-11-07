//! Style controls of the selected text layer, in two layouts: the inspector
//! section (shade-web `TextLayerEditor.tsx`) and the floating on-canvas bar
//! (shade-web `TextQuickControls.tsx`).

use gpui::{
    div, prelude::*, px, Context, Entity, Focusable, Hsla, Rgba, SharedString, Subscription,
    Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_component::input::{InputEvent, InputState, NumberInput, NumberInputEvent, StepAction};
use gpui_component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_component::{h_flex, v_flex, Sizable};
use shade_app::editor::{TextLayerValues, UpdateTextStyleParams};

use crate::store::Store;
use crate::theme::{spacing, Style};

pub const WEIGHTS: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];
pub const ALIGNS: [&str; 4] = ["left", "center", "right", "justify"];
/// Max width a layer gets when auto width is switched off (shade-web).
pub const DEFAULT_MAX_WIDTH: f32 = 240.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextStyleLayout {
    Inspector,
    Quick,
}

#[derive(Clone, PartialEq)]
pub struct Choice<V: Clone + PartialEq> {
    pub value: V,
    pub title: SharedString,
}

impl<V: Clone + PartialEq> SelectItem for Choice<V> {
    type Value = V;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &V {
        &self.value
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NumberField {
    Size,
    LineHeight,
    LetterSpacing,
    MaxWidth,
    X,
    Y,
}

impl NumberField {
    pub const ALL: [NumberField; 6] = [
        Self::Size,
        Self::LineHeight,
        Self::LetterSpacing,
        Self::MaxWidth,
        Self::X,
        Self::Y,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Size => "Size (px)",
            Self::LineHeight => "Line height",
            Self::LetterSpacing => "Letter spacing",
            Self::MaxWidth => "Max width (px)",
            Self::X => "X",
            Self::Y => "Y",
        }
    }

    pub fn step(self) -> f32 {
        match self {
            Self::LineHeight => 0.05,
            Self::LetterSpacing => 0.5,
            _ => 1.0,
        }
    }

    pub fn value(self, text: &TextLayerValues) -> Option<f32> {
        Some(match self {
            Self::Size => text.style.size_px.round(),
            Self::LineHeight => text.style.line_height,
            Self::LetterSpacing => text.style.letter_spacing,
            Self::MaxWidth => return text.style.max_width,
            Self::X => text.transform.tx,
            Self::Y => text.transform.ty,
        })
    }

    pub fn format(self, value: Option<f32>) -> String {
        value.map_or_else(String::new, |v| format!("{}", (v * 100.0).round() / 100.0))
    }

    /// Store `value` (`None` = empty field) on text layer `idx`.
    pub fn apply(self, idx: usize, value: Option<f32>, store: &mut Store, cx: &mut Context<Store>) {
        let Some(text) = store.text_layer(idx) else {
            return;
        };
        if self.value(text) == value {
            return;
        }
        let (tx, ty) = (text.transform.tx, text.transform.ty);
        let mut params = UpdateTextStyleParams {
            layer_idx: idx,
            ..UpdateTextStyleParams::default()
        };
        match (self, value) {
            (Self::Size, Some(v)) => params.size_px = Some(v.clamp(1.0, 2000.0).round()),
            (Self::LineHeight, Some(v)) => params.line_height = Some(v.clamp(0.1, 4.0)),
            (Self::LetterSpacing, Some(v)) => params.letter_spacing = Some(v.clamp(-100.0, 300.0)),
            (Self::MaxWidth, v) => params.max_width = Some(v.filter(|v| *v > 0.0)),
            (Self::X, Some(v)) => return store.set_text_position(idx, v, ty, cx),
            (Self::Y, Some(v)) => return store.set_text_position(idx, tx, v, cx),
            (_, None) => return,
        }
        store.update_text_style(params, cx);
    }
}

pub struct TextStyleEditor {
    pub store: Entity<Store>,
    pub layout: TextStyleLayout,
    pub font: Entity<SelectState<Vec<Choice<u64>>>>,
    pub weight: Entity<SelectState<Vec<Choice<u16>>>>,
    pub numbers: Vec<(NumberField, Entity<InputState>)>,
    pub color: Entity<ColorPickerState>,
    /// Quick layout: second row shown.
    pub expanded: bool,
    pub shown_fonts: Vec<u64>,
    pub _subscriptions: Vec<Subscription>,
}

impl TextStyleEditor {
    pub fn new(
        store: Entity<Store>,
        layout: TextStyleLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let font = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let weights = WEIGHTS
            .iter()
            .map(|w| Choice {
                value: *w,
                title: w.to_string().into(),
            })
            .collect();
        let weight = cx.new(|cx| SelectState::new(weights, None, window, cx));
        let color = cx.new(|cx| ColorPickerState::new(window, cx));
        let mut subscriptions = Vec::new();

        let target = store.clone();
        subscriptions.push(cx.subscribe(&font, move |_, _, event, cx| {
            let SelectEvent::Confirm(Some(font_id)) = event else {
                return;
            };
            let font_id = *font_id;
            target.update(cx, |s, cx| style_patch(s, cx, |p| p.font_id = Some(font_id)));
        }));
        let target = store.clone();
        subscriptions.push(cx.subscribe(&weight, move |_, _, event, cx| {
            let SelectEvent::Confirm(Some(weight)) = event else {
                return;
            };
            let weight = *weight;
            target.update(cx, |s, cx| style_patch(s, cx, |p| p.weight = Some(weight)));
        }));
        let target = store.clone();
        subscriptions.push(cx.subscribe(&color, move |_, _, event, cx| {
            let ColorPickerEvent::Change(Some(color)) = event else {
                return;
            };
            let rgba = Rgba::from(*color);
            target.update(cx, |s, cx| {
                let alpha = s.selected_text_layer().map_or(1.0, |(_, t)| t.style.color[3]);
                let linear = [srgb_to_linear(rgba.r), srgb_to_linear(rgba.g), srgb_to_linear(rgba.b), alpha];
                if s.selected_text_layer().is_some_and(|(_, t)| colors_match(t.style.color, linear)) {
                    return;
                }
                style_patch(s, cx, |p| p.color = Some(linear));
            });
        }));

        let fields: &[NumberField] = match layout {
            TextStyleLayout::Inspector => &NumberField::ALL,
            TextStyleLayout::Quick => &NumberField::ALL[..4],
        };
        let numbers = fields
            .iter()
            .map(|&field| {
                let input = cx.new(|cx| InputState::new(window, cx));
                let target = store.clone();
                subscriptions.push(cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let text = input.read(cx).value();
                    let value = text.trim().parse::<f32>().ok().filter(|v| v.is_finite());
                    // Only max width treats an empty field as a value (no wrap).
                    if value.is_none() && !(field == NumberField::MaxWidth && text.trim().is_empty()) {
                        return;
                    }
                    target.update(cx, |s, cx| {
                        if let Some((idx, _)) = s.selected_text_layer() {
                            field.apply(idx, value, s, cx);
                        }
                    });
                }));
                let target = store.clone();
                subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    move |_, input, event: &NumberInputEvent, window, cx| {
                        let NumberInputEvent::Step(action) = event;
                        let sign = match action {
                            StepAction::Increment => 1.0,
                            StepAction::Decrement => -1.0,
                        };
                        let current = target
                            .read(cx)
                            .selected_text_layer()
                            .and_then(|(_, text)| field.value(text))
                            .unwrap_or(0.0);
                        let next = current + sign * field.step();
                        input.update(cx, |i, cx| i.set_value(field.format(Some(next)), window, cx));
                        target.update(cx, |s, cx| {
                            if let Some((idx, _)) = s.selected_text_layer() {
                                field.apply(idx, Some(next), s, cx);
                            }
                        });
                    },
                ));
                (field, input)
            })
            .collect();

        subscriptions.push(cx.observe_in(&store, window, |this: &mut Self, _, window, cx| {
            this.sync(window, cx);
        }));
        let mut editor = Self {
            store,
            layout,
            font,
            weight,
            numbers,
            color,
            expanded: false,
            shown_fonts: Vec::new(),
            _subscriptions: subscriptions,
        };
        editor.sync(window, cx);
        editor
    }

    /// Push the selected text layer's style into the widgets.
    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.store.read(cx);
        let Some((_, text)) = state.selected_text_layer() else {
            return;
        };
        let fonts: Vec<Choice<u64>> = state
            .layer_tools
            .fonts
            .iter()
            .map(|f| Choice {
                value: f.font_id,
                title: if f.is_system {
                    f.family.clone().into()
                } else {
                    format!("{} (#{})", f.family, f.font_id).into()
                },
            })
            .collect();
        let font_ids: Vec<u64> = fonts.iter().map(|f| f.value).collect();
        let (font_id, weight, color) = (text.style.font_id, text.style.weight, text.style.color);
        let values: Vec<(Entity<InputState>, String)> = self
            .numbers
            .iter()
            .map(|(field, input)| (input.clone(), field.format(field.value(text))))
            .collect();
        if font_ids != self.shown_fonts {
            self.shown_fonts = font_ids;
            self.font.update(cx, |s, cx| s.set_items(fonts, window, cx));
        }
        if self.font.read(cx).selected_value() != Some(&font_id) {
            self.font.update(cx, |s, cx| s.set_selected_value(&font_id, window, cx));
        }
        if self.weight.read(cx).selected_value() != Some(&weight) {
            self.weight.update(cx, |s, cx| s.set_selected_value(&weight, window, cx));
        }
        for (input, value) in values {
            let editing = input.read(cx).focus_handle(cx).is_focused(window);
            if !editing && input.read(cx).value() != value.as_str() {
                input.update(cx, |i, cx| i.set_value(value, window, cx));
            }
        }
        let srgb = Hsla::from(Rgba {
            r: linear_to_srgb(color[0]),
            g: linear_to_srgb(color[1]),
            b: linear_to_srgb(color[2]),
            a: 1.0,
        });
        let shown = self.color.read(cx).value().map(Rgba::from);
        let differs = shown.is_none_or(|c| {
            colors_match(
                [srgb_to_linear(c.r), srgb_to_linear(c.g), srgb_to_linear(c.b), color[3]],
                color,
            )
            .then_some(())
            .is_none()
        });
        if differs {
            self.color.update(cx, |s, cx| s.set_value(srgb, window, cx));
        }
        cx.notify();
    }

    pub fn number(&self, field: NumberField) -> NumberInput {
        let (_, input) = self
            .numbers
            .iter()
            .find(|(f, _)| *f == field)
            .expect("field exists in this layout");
        NumberInput::new(input).small()
    }

    pub fn align_buttons(&self, idx: usize, align: &str) -> impl IntoElement {
        h_flex().gap(spacing::XS5).children(ALIGNS.iter().map(|&value| {
            let store = self.store.clone();
            Button::new(SharedString::from(format!("align-{value}")))
                .small()
                .label(capitalize(value))
                .map(|b| if align == value { b.primary() } else { b.outline() })
                .on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| {
                        s.update_text_style(
                            UpdateTextStyleParams {
                                layer_idx: idx,
                                align: Some(value.into()),
                                ..UpdateTextStyleParams::default()
                            },
                            cx,
                        )
                    })
                })
        }))
    }

    pub fn italic_toggle(&self, idx: usize, italic: bool) -> impl IntoElement {
        let store = self.store.clone();
        Checkbox::new("text-italic")
            .label("Italic")
            .checked(italic)
            .on_click(move |checked, _, cx| {
                let italic = *checked;
                store.update(cx, |s, cx| {
                    s.update_text_style(
                        UpdateTextStyleParams {
                            layer_idx: idx,
                            italic: Some(italic),
                            ..UpdateTextStyleParams::default()
                        },
                        cx,
                    )
                })
            })
    }

    pub fn render_inspector(&self, shown: &ShownText, style: &Style) -> gpui::AnyElement {
        let idx = shown.idx;
        let label = |text: &'static str| div().text_color(style.text_faint).child(text.to_uppercase());
        let field = |f: NumberField| v_flex().flex_1().gap(spacing::XS5).child(label(f.label())).child(self.number(f));
        let upload = self.store.clone();
        let prune = self.store.clone();
        v_flex()
            .gap(spacing::XS3)
            .px(spacing::XS3)
            .py(spacing::XS4)
            .child(div().text_color(style.text_strong).child("TEXT"))
            .child(
                v_flex()
                    .gap(spacing::XS5)
                    .child(
                        h_flex()
                            .justify_between()
                            .child(label("Font"))
                            .child(
                                Button::new("font-upload")
                                    .ghost()
                                    .small()
                                    .label("+ Upload")
                                    .on_click(move |_, _, cx| {
                                        upload.update(cx, |s, cx| s.add_font_file(idx, cx))
                                    }),
                            ),
                    )
                    .child(Select::new(&self.font).small())
                    .child(
                        Button::new("font-prune")
                            .ghost()
                            .small()
                            .label("Prune unused fonts")
                            .on_click(move |_, _, cx| prune.update(cx, |s, cx| s.prune_fonts(cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap(spacing::XS4)
                    .child(field(NumberField::Size))
                    .child(field(NumberField::LineHeight))
                    .child(field(NumberField::LetterSpacing)),
            )
            .child(
                v_flex()
                    .gap(spacing::XS5)
                    .child(label("Color"))
                    .child(ColorPicker::new(&self.color).small()),
            )
            .child(
                v_flex()
                    .gap(spacing::XS5)
                    .child(label("Weight"))
                    .child(Select::new(&self.weight).small()),
            )
            .child(self.italic_toggle(idx, shown.italic))
            .child(
                v_flex()
                    .gap(spacing::XS5)
                    .child(label("Align"))
                    .child(self.align_buttons(idx, &shown.align)),
            )
            .child(field(NumberField::MaxWidth))
            .child(
                v_flex().gap(spacing::XS5).child(label("Position (canvas px)")).child(
                    h_flex()
                        .gap(spacing::XS4)
                        .child(field(NumberField::X))
                        .child(field(NumberField::Y)),
                ),
            )
            .into_any_element()
    }

    pub fn render_quick(&self, shown: &ShownText, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (idx, italic, auto_width) = (shown.idx, shown.italic, shown.auto_width);
        let italic_store = self.store.clone();
        let width_store = self.store.clone();
        let first = h_flex()
            .gap(spacing::XS4)
            .child(Select::new(&self.font).small().w(px(120.)))
            .child(self.number(NumberField::Size).flex_none().w(px(96.)))
            .child(Select::new(&self.weight).small().w(px(76.)))
            .child(ColorPicker::new(&self.color).small())
            .child(
                Button::new("quick-italic")
                    .small()
                    .label("I")
                    .italic()
                    .map(|b| if italic { b.primary() } else { b.outline() })
                    .on_click(move |_, _, cx| {
                        italic_store.update(cx, |s, cx| style_patch(s, cx, |p| p.italic = Some(!italic)))
                    }),
            )
            .child(
                Button::new("quick-expand")
                    .small()
                    .outline()
                    .label(if self.expanded { "−" } else { "+" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        cx.notify();
                    })),
            );
        let second = self.expanded.then(|| {
            h_flex()
                .gap(spacing::XS4)
                .child(self.number(NumberField::LineHeight).flex_none().w(px(84.)))
                .child(self.number(NumberField::LetterSpacing).flex_none().w(px(84.)))
                .child(
                    Checkbox::new("quick-auto-width")
                        .label("Auto")
                        .checked(auto_width)
                        .on_click(move |checked, _, cx| {
                            let max_width = (!*checked).then_some(DEFAULT_MAX_WIDTH);
                            width_store.update(cx, |s, cx| style_patch(s, cx, |p| p.max_width = Some(max_width)))
                        }),
                )
                .when(!auto_width, |row| row.child(self.number(NumberField::MaxWidth).flex_none().w(px(84.))))
                .child(self.align_buttons(idx, &shown.align))
        });
        v_flex().gap(spacing::XS4).child(first).children(second).into_any_element()
    }
}

impl Render for TextStyleEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let Some(shown) = self.store.read(cx).selected_text_layer().map(|(idx, text)| ShownText {
            idx,
            italic: text.style.italic,
            auto_width: text.style.max_width.is_none(),
            align: text.style.align.clone(),
        }) else {
            return div().into_any_element();
        };
        match self.layout {
            TextStyleLayout::Inspector => self.render_inspector(&shown, &style),
            TextStyleLayout::Quick => self.render_quick(&shown, cx),
        }
    }
}

/// What the layouts read from the selected text layer.
pub struct ShownText {
    pub idx: usize,
    pub italic: bool,
    pub auto_width: bool,
    pub align: String,
}

/// Patch the selected text layer's style.
pub fn style_patch(
    store: &mut Store,
    cx: &mut Context<Store>,
    patch: impl FnOnce(&mut UpdateTextStyleParams),
) {
    let Some((layer_idx, _)) = store.selected_text_layer() else {
        return;
    };
    let mut params = UpdateTextStyleParams {
        layer_idx,
        ..UpdateTextStyleParams::default()
    };
    patch(&mut params);
    store.update_text_style(params, cx);
}

pub fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// sRGB -> linear, IEC 61966-2-1.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Equal at 8-bit sRGB precision (what the picker can express).
pub fn colors_match(a: [f32; 4], b: [f32; 4]) -> bool {
    let q = |c: f32| (linear_to_srgb(c) * 255.0).round() as i32;
    (0..3).all(|i| q(a[i]) == q(b[i])) && a[3] == b[3]
}
