//! Window toolbar (port of `shade-web/src/ui/components/Toolbar.tsx`), drawn in
//! the transparent macOS titlebar via gpui-component's `TitleBar`.

use gpui::{div, point, prelude::*, px, Action, App, Entity, FontWeight, Pixels, Point};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, ActiveTheme, Disableable, Icon, TitleBar};

use crate::actions::{Export, Open};
use crate::store::{Store, View};
use crate::theme::{self, radius, spacing, Style};

/// Height of `Toolbar.tsx`: 12px padding + 32px row + 12px padding. Elsewhere
/// there are no traffic lights to make room for, so the bar stays compact.
pub const TOOLBAR_HEIGHT: Pixels = if cfg!(target_os = "macos") { px(56.) } else { px(40.) };
/// Height of a view switch segment; the switch adds 4px of padding and keeps
/// 6px of air above and below in the compact bar.
const SEGMENT_HEIGHT: Pixels = if cfg!(target_os = "macos") { px(28.) } else { px(24.) };
/// Traffic lights at x 18 on the toolbar row; gpui centers the
/// buttons at `y + button_height / 2`, so this keeps them on the row's center.
pub const TRAFFIC_LIGHT_POSITION: Point<Pixels> = point(px(18.), px(21.));

pub const ICON_OPEN: &[u8] = include_bytes!("../../assets/icons/upload.svg");
pub const ICON_EXPORT: &[u8] = include_bytes!("../../assets/icons/save.svg");

pub fn render(state: &Store, store: &Entity<Store>, cx: &App) -> impl IntoElement {
    let style = cx.global::<Style>();

    TitleBar::new()
        .h(TOOLBAR_HEIGHT)
        .bg(cx.theme().title_bar)
        .child(view_switch(state, store, style))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .truncate()
                .text_color(style.text_muted)
                .child(state.status_text()),
        )
        .child(
            h_flex()
                .id("toolbar-actions")
                .occlude()
                .gap(spacing::XS4)
                .pr(spacing::XS2)
                .child(
                    action_button("export", ICON_EXPORT, Export)
                        .ghost()
                        .label("Export")
                        .disabled(state.document.is_none()),
                )
                .child(action_button("open", ICON_OPEN, Open).ghost().label("Open")),
        )
}

/// Library / Editing segmented switch.
pub fn view_switch(state: &Store, store: &Entity<Store>, style: &Style) -> impl IntoElement {
    let style = *style;
    let segment = |id: &'static str, label: &'static str, selected: bool, enabled: bool, library: bool| {
        div()
            .id(id)
            .h(SEGMENT_HEIGHT)
            .px(px(10.))
            .flex()
            .items_center()
            // Concentric with the switch's corners, 2px further out.
            .rounded(radius::XS4)
            .font_weight(FontWeight::MEDIUM)
            .map(|segment| match (selected, enabled) {
                (true, _) => segment
                    .bg(style.surface_active.opacity(1.4))
                    .text_color(style.text)
                    .shadow_xs(),
                (false, true) => segment
                    .cursor_pointer()
                    .text_color(style.text_muted)
                    .hover(|segment| segment.bg(style.surface_hover).text_color(style.text)),
                (false, false) => segment.text_color(style.text_faint.opacity(0.6)),
            })
            .child(label)
            .when(enabled && !selected, |segment| {
                let store = store.clone();
                segment.on_click(move |_, _, cx| {
                    store.update(cx, |state, cx| {
                        if library {
                            state.show_library(cx);
                        } else {
                            state.show_editor(cx);
                        }
                    })
                })
            })
    };
    h_flex()
        .id("view-switch")
        // The title bar is a window-drag region: on Windows a press there is the OS's
        // (it starts a window move and the click never lands) unless something on top
        // blocks the hit test.
        .occlude()
        // Elsewhere the title bar's own 12px padding already lines it up with the panels below.
        .when(cfg!(target_os = "macos"), |switch| switch.ml(spacing::XS2))
        .p(px(2.))
        .gap(px(2.))
        .rounded(radius::SM)
        .bg(style.surface)
        .child(segment("view-library", "Library", state.view == View::Library, true, true))
        .child(segment(
            "view-editor",
            "Editing",
            state.view == View::Editor,
            state.document.is_some(),
            false,
        ))
}

pub fn action_button(id: &'static str, icon: &'static [u8], action: impl Action) -> Button {
    Button::new(id)
        .icon(Icon::default().data(icon))
        .text_size(theme::FONT_SIZE)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}
