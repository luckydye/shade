//! Inspector panel: gpui-component sliders bound to the store's first
//! adjustment layer.

use gpui::{div, prelude::*, px, Context, Entity, Subscription, Window};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{h_flex, v_flex, ActiveTheme};

use crate::adjustments::AdjustmentField;
use crate::store::Store;
use crate::theme::{spacing, Style};
use crate::views::frame_panel::FramePanel;

pub const INSPECTOR_WIDTH: gpui::Pixels = px(300.);

pub struct Inspector {
    pub store: Entity<Store>,
    pub sliders: Vec<(AdjustmentField, Entity<SliderState>)>,
    pub presets: Entity<crate::views::presets_panel::PresetsPanel>,
    pub frame_panel: Entity<FramePanel>,
    pub _subscriptions: Vec<Subscription>,
}

impl Inspector {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let sliders = AdjustmentField::ALL
            .into_iter()
            .map(|field| {
                let (min, max) = field.range();
                let slider = cx.new(|_| SliderState::new().min(min).max(max).step(0.01));
                let target = store.clone();
                subscriptions.push(cx.subscribe(&slider, move |_, _, event, cx| {
                    if let SliderEvent::Change(value) = event {
                        let value = value.start();
                        target.update(cx, |s, cx| s.set_adjustment(field, value, cx));
                    }
                }));
                (field, slider)
            })
            .collect();
        // Push store changes (snapshots, undo, image switch) into the sliders.
        subscriptions.push(cx.observe_in(&store, window, |this: &mut Self, store, window, cx| {
            let Some((_, values)) = store.read(cx).adjustment_layer() else {
                return;
            };
            let targets: Vec<f32> = this.sliders.iter().map(|(f, _)| f.value(values)).collect();
            for ((_, slider), value) in this.sliders.iter().zip(targets) {
                if slider.read(cx).value().start() != value {
                    slider.update(cx, |s, cx| s.set_value(value, window, cx));
                }
            }
            cx.notify();
        }));
        let presets =
            cx.new(|cx| crate::views::presets_panel::PresetsPanel::new(store.clone(), window, cx));
        let frame_panel = cx.new(|cx| FramePanel::new(store.clone(), window, cx));
        Self {
            store,
            sliders,
            presets,
            frame_panel,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for Inspector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.store.read(cx);
        let style = cx.global::<Style>();
        let values = state.adjustment_layer().map(|(_, values)| values);

        v_flex()
            .w(INSPECTOR_WIDTH)
            .h_full()
            .flex_shrink_0()
            .p(spacing::XS2)
            .gap(spacing::XS2)
            .bg(cx.theme().sidebar)
            .border_l_1()
            .border_color(style.border)
            .child(
                div()
                    .text_color(style.text_strong)
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Adjustments"),
            )
            .children(values.map(|values| {
                v_flex().gap(spacing::XS2).children(self.sliders.iter().map(|(field, slider)| {
                    v_flex()
                        .gap(spacing::XS5)
                        .child(
                            h_flex()
                                .justify_between()
                                .child(div().text_color(style.text_strong).child(field.label()))
                                .child(
                                    div()
                                        .text_color(style.text_muted)
                                        .child(field.format(field.value(values))),
                                ),
                        )
                        .child(Slider::new(slider))
                }))
            }))
            .child(self.presets.clone())
            .child(self.frame_panel.clone())
    }
}
