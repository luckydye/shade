//! Inspector panel: gpui-component sliders bound to `AppState::edits`.

use gpui::{div, prelude::*, px, Context, Entity, Subscription, Window};
use gpui_component::button::Button;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{h_flex, v_flex, ActiveTheme, Sizable};

use crate::state::{AppState, EditField};
use crate::theme::{spacing, Style};

pub const INSPECTOR_WIDTH: gpui::Pixels = px(300.);

pub struct Inspector {
    pub state: Entity<AppState>,
    pub sliders: Vec<(EditField, Entity<SliderState>)>,
    pub _subscriptions: Vec<Subscription>,
}

impl Inspector {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let sliders = EditField::ALL
            .into_iter()
            .map(|field| {
                let (min, max) = field.range();
                let slider = cx.new(|_| SliderState::new().min(min).max(max).step(0.01));
                let target = state.clone();
                subscriptions.push(cx.subscribe(&slider, move |_, _, event, cx| {
                    if let SliderEvent::Change(value) = event {
                        let value = value.start();
                        target.update(cx, |s, cx| s.set_edit(field, value, cx));
                    }
                }));
                (field, slider)
            })
            .collect();
        // Push external edit changes (reset, photo switch) back into the sliders.
        subscriptions.push(cx.observe_in(&state, window, |this: &mut Self, state, window, cx| {
            let edits = state.read(cx).edits;
            for (field, slider) in &this.sliders {
                let value = edits.get(*field);
                if slider.read(cx).value().start() != value {
                    slider.update(cx, |s, cx| s.set_value(value, window, cx));
                }
            }
            cx.notify();
        }));
        Self {
            state,
            sliders,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for Inspector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let style = cx.global::<Style>();
        let title = state
            .selected_photo()
            .expect("inspector is only shown with a selected photo")
            .name
            .clone();
        let edits = state.edits;
        let target = self.state.clone();

        v_flex()
            .w(INSPECTOR_WIDTH)
            .h_full()
            .flex_shrink_0()
            .p(spacing::XS2)
            .gap(spacing::XS2)
            .bg(cx.theme().sidebar)
            .border_l_1()
            .border_color(style.border)
            .child(div().text_color(style.text_strong).font_weight(gpui::FontWeight::BOLD).child(title))
            .children(self.sliders.iter().map(|(field, slider)| {
                v_flex()
                    .gap(spacing::XS5)
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().text_color(style.text_strong).child(field.label()))
                            .child(
                                div()
                                    .text_color(style.text_muted)
                                    .child(field.format(edits.get(*field))),
                            ),
                    )
                    .child(Slider::new(slider))
            }))
            .child(
                Button::new("reset")
                    .small()
                    .label("Reset")
                    .on_click(move |_, _, cx| target.update(cx, |s, cx| s.reset_edits(cx))),
            )
    }
}
