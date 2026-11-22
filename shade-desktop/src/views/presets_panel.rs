//! Image snapshots and presets in the inspector's Presets tab (port of
//! `PresetsPanel` + "Image Snapshots" in `components/Inspector.tsx`). Data
//! and operations live on the store (`presets.rs`); this view only keeps the
//! rename editor.
//!
//! Snapshots come first: on top, or on the left in the horizontal inspector,
//! where the two lists sit side by side, their rows in columns that fit the
//! height.

use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, SharedString, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{h_flex, v_flex, Disableable, Icon, Sizable};

use crate::views::inspector::BOTTOM_COLUMN_WIDTH;
use shade_gpui::icons::ICON_TRASH;
use shade_gpui::store::Store;
use shade_gpui::theme::{radius, spacing, Style};

/// Rows per column in the horizontal layout, so a column fits the bottom
/// dock's height: one-line preset rows (32px) and two-line snapshot rows.
pub const PRESETS_PER_COLUMN: usize = 6;
pub const SNAPSHOTS_PER_COLUMN: usize = 4;

pub struct PresetsPanel {
    pub store: Entity<Store>,
    /// Lists side by side in columns, or one after the other.
    pub horizontal: bool,
    /// Preset being renamed and its editor.
    pub renaming: Option<(String, Entity<InputState>)>,
    /// Just-saved preset whose rename starts once it is listed.
    pub rename_when_listed: Option<String>,
    pub _rename_subscription: Option<Subscription>,
    pub _store_subscription: Subscription,
}

impl PresetsPanel {
    pub fn new(
        store: Entity<Store>,
        horizontal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store_subscription =
            cx.observe_in(&store, window, |this: &mut Self, store, window, cx| {
                let listed = this.rename_when_listed.as_ref().is_some_and(|name| {
                    store.read(cx).presets.iter().any(|p| &p.name == name)
                });
                if listed {
                    let name = this.rename_when_listed.take().expect("checked above");
                    this.start_rename(name, window, cx);
                }
                cx.notify();
            });
        Self {
            store,
            horizontal,
            renaming: None,
            rename_when_listed: None,
            _rename_subscription: None,
            _store_subscription: store_subscription,
        }
    }

    pub fn save_preset(&mut self, cx: &mut Context<Self>) {
        let name = self.store.read(cx).next_preset_name();
        self.rename_when_listed = Some(name.clone());
        self.store.update(cx, |s, cx| s.save_preset(name, cx));
    }

    pub fn start_rename(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self._rename_subscription = Some(cx.subscribe_in(
            &input,
            window,
            |this: &mut Self, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.finish_rename(cx);
                }
            },
        ));
        self.renaming = Some((name, input));
        cx.notify();
    }

    pub fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some((old_name, input)) = self.renaming.take() else {
            return;
        };
        let new_name = input.read(cx).value().to_string();
        self.store
            .update(cx, |s, cx| s.rename_preset(old_name, new_name, cx));
        cx.notify();
    }

    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        cx.notify();
    }
}

impl Render for PresetsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = *cx.global::<Style>();
        let state = self.store.read(cx);
        let no_document = state.document.is_none();

        let preset_rows = state.presets.iter().enumerate().map(|(i, preset)| {
            let editing = self
                .renaming
                .as_ref()
                .filter(|(name, _)| name == &preset.name)
                .map(|(_, input)| input.clone());
            let name_cell = match editing {
                Some(input) => div()
                    .on_key_down(cx.listener(
                        |this, event: &gpui::KeyDownEvent, _, cx| {
                            if event.keystroke.key == "escape" {
                                this.cancel_rename(cx);
                            }
                        },
                    ))
                    .child(Input::new(&input).small())
                    .into_any_element(),
                None => {
                    let name = preset.name.clone();
                    let read_only = preset.read_only;
                    div()
                        .id(("preset-name", i))
                        .truncate()
                        .text_color(style.text_strong)
                        .opacity(0.8)
                        .child(preset.name.clone())
                        .on_click(cx.listener(
                            move |this, event: &gpui::ClickEvent, window, cx| {
                                if event.click_count() == 2 && !read_only {
                                    this.start_rename(name.clone(), window, cx);
                                }
                            },
                        ))
                        .into_any_element()
                }
            };
            let load_name = preset.name.clone();
            let delete_name = preset.name.clone();
            item_row()
                .bg(style.slider_track)
                .child(div().flex_1().min_w_0().child(name_cell))
                .child(
                    Button::new(("preset-load", i))
                        .xsmall()
                        .outline()
                        .label("Load")
                        .disabled(no_document)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let name = load_name.clone();
                            this.store.update(cx, |s, cx| s.load_preset(name, cx));
                        })),
                )
                .child(
                    Button::new(("preset-delete", i))
                        .xsmall()
                        .ghost()
                        .icon(Icon::default().data(ICON_TRASH))
                        .tooltip("Delete preset")
                        .disabled(preset.read_only)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let name = delete_name.clone();
                            this.store.update(cx, |s, cx| s.delete_preset(name, cx));
                        })),
                )
                .into_any_element()
        });

        let snapshot_rows = state.snapshots.iter().enumerate().map(|(i, snapshot)| {
            let id = snapshot.id.clone();
            item_row()
                .bg(style.slider_track)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_color(style.text_strong)
                                .opacity(0.8)
                                .child(format!("Version {}", snapshot.display_index)),
                        )
                        .child(
                            div()
                                .text_color(style.text_faint)
                                .child(snapshot.created_at_label()),
                        ),
                )
                .when(snapshot.is_current, |row| {
                    row.child(div().text_color(style.text_muted).child("Current"))
                })
                .child(
                    Button::new(("snapshot-load", i))
                        .xsmall()
                        .outline()
                        .label("Load")
                        .disabled(no_document || snapshot.is_current)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let id = id.clone();
                            this.store.update(cx, |s, cx| s.load_snapshot(id, cx));
                        })),
                )
                .into_any_element()
        });

        let presets_header = h_flex()
            .justify_between()
            .gap(spacing::XS5)
            .child(section_title("Saved Presets", state.presets.len(), &style))
            .child(
                Button::new("preset-save")
                    .xsmall()
                    .outline()
                    .label("Save")
                    .disabled(no_document)
                    .on_click(cx.listener(|this, _, _, cx| this.save_preset(cx))),
            );
        let snapshots_header = h_flex()
            .justify_between()
            .gap(spacing::XS3)
            .child(section_title(
                "Image Snapshots",
                state.snapshots.len(),
                &style,
            ))
            .child(
                Button::new("snapshot-save")
                    .xsmall()
                    .outline()
                    .label("Save")
                    .disabled(no_document)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.save_snapshot(cx));
                    })),
            );
        let mut presets: Vec<AnyElement> = preset_rows.collect();
        if presets.is_empty() {
            presets.push(empty_state("No presets saved yet.", &style).into_any_element());
        }
        let mut snapshots: Vec<AnyElement> = snapshot_rows.collect();
        if snapshots.is_empty() {
            snapshots.push(empty_state("No snapshots yet.", &style).into_any_element());
        }

        // One column: the snapshots stay put on top (scrolling on their own
        // once there are many), the presets scroll under their header.
        if !self.horizontal {
            return v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex_none()
                        .border_b_1()
                        .border_color(style.panel_border)
                        .child(
                            div()
                                .id("snapshots-list")
                                .max_h(px(280.))
                                .overflow_y_scrollbar()
                                .p(spacing::XS4)
                                .child(
                                    v_flex()
                                        .gap(spacing::XS5)
                                        .child(snapshots_header)
                                        .children(snapshots),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .px(spacing::XS4)
                        .pt(spacing::XS4)
                        .pb(spacing::XS5)
                        .child(presets_header),
                )
                .child(
                    div()
                        .id("presets-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .px(spacing::XS4)
                        .pb(spacing::XS4)
                        .child(v_flex().gap(spacing::XS5).children(presets)),
                );
        }
        // Like the horizontal inspector's sections: the header over columns
        // of rows, a rule after each list.
        let list = |header: gpui::Div, rows: Vec<AnyElement>, per_column| {
            v_flex()
                .h_full()
                .flex_none()
                .gap(spacing::XS5)
                .px(spacing::XS4)
                .py(spacing::XS5)
                .border_r_1()
                .border_color(style.panel_border)
                .child(header.h(px(28.)).w(BOTTOM_COLUMN_WIDTH))
                .child(h_flex().items_start().gap(spacing::XS3).children(
                    columns(rows, per_column).into_iter().map(|column| {
                        v_flex()
                            .flex_none()
                            .w(BOTTOM_COLUMN_WIDTH)
                            .gap(spacing::XS5)
                            .children(column)
                    }),
                ))
        };
        h_flex()
            .h_full()
            .items_start()
            .child(list(snapshots_header, snapshots, SNAPSHOTS_PER_COLUMN))
            .child(list(presets_header, presets, PRESETS_PER_COLUMN))
    }
}

/// `rows` in columns of `per_column`, in order.
pub fn columns(rows: Vec<AnyElement>, per_column: usize) -> Vec<Vec<AnyElement>> {
    let mut rows = rows.into_iter().peekable();
    let mut columns = Vec::new();
    while rows.peek().is_some() {
        columns.push(rows.by_ref().take(per_column).collect());
    }
    columns
}

pub fn item_row() -> gpui::Div {
    h_flex()
        .min_h(px(32.))
        .gap(spacing::XS4)
        .rounded(radius::SM)
        .px(spacing::XS4)
        .py(px(6.))
}

pub fn section_title(
    title: &'static str,
    count: usize,
    style: &Style,
) -> impl IntoElement {
    h_flex()
        .gap(spacing::XS4)
        .child(div().text_color(style.text).child(title))
        .when(count > 0, |row| {
            row.child(
                div()
                    .text_color(style.text_muted)
                    .child(SharedString::from(count.to_string())),
            )
        })
}

pub fn empty_state(message: &'static str, style: &Style) -> impl IntoElement {
    div()
        .rounded(radius::XS4)
        .bg(style.surface_subtle)
        .px(spacing::XS4)
        .py(spacing::XS4)
        .text_color(style.text_faint)
        .child(message)
}
