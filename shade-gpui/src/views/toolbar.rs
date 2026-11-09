//! Window toolbar (port of `shade-web/src/ui/components/Toolbar.tsx`), drawn in
//! the transparent macOS titlebar via gpui-component's `TitleBar`.

use gpui::{div, point, prelude::*, px, Action, App, FontWeight, Pixels, Point};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, ActiveTheme, Disableable, Icon, TitleBar};

use crate::actions::{Export, Open, ShowEditor, ShowLibrary};
use crate::store::{Store, View};
use crate::theme::{self, radius, spacing, Style};

/// Height of `Toolbar.tsx`: 12px padding + 32px row + 12px padding.
pub const TOOLBAR_HEIGHT: Pixels = px(56.);
/// Traffic lights at x 18 on the toolbar row; gpui centers the
/// buttons at `y + button_height / 2`, so this keeps them on the row's center.
pub const TRAFFIC_LIGHT_POSITION: Point<Pixels> = point(px(18.), px(21.));

pub const ICON_OPEN: &[u8] = include_bytes!("../../assets/icons/upload.svg");
pub const ICON_EXPORT: &[u8] = include_bytes!("../../assets/icons/save.svg");

pub fn render(state: &Store, cx: &App) -> impl IntoElement {
    let style = cx.global::<Style>();

    TitleBar::new()
        .h(TOOLBAR_HEIGHT)
        .bg(cx.theme().title_bar)
        .child(view_switch(state, style))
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
pub fn view_switch(state: &Store, style: &Style) -> impl IntoElement {
    let style = *style;
    let segment = |id: &'static str, label: &'static str, selected: bool, enabled: bool, action: Box<dyn Action>| {
        div()
            .id(id)
            .h(px(28.))
            .px(spacing::XS3)
            .flex()
            .items_center()
            .rounded(radius::SM)
            .font_weight(FontWeight::MEDIUM)
            .map(|segment| match (selected, enabled) {
                (true, _) => segment.bg(style.surface_active.opacity(1.4)).text_color(style.text),
                (false, true) => segment
                    .cursor_pointer()
                    .text_color(style.text_muted)
                    .hover(|segment| segment.bg(style.surface_hover).text_color(style.text)),
                (false, false) => segment.text_color(style.text_faint.opacity(0.6)),
            })
            .child(label)
            .when(enabled && !selected, |segment| {
                segment.on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            })
    };
    h_flex()
        .ml(spacing::XS2)
        .p(px(2.))
        .gap(px(2.))
        .rounded(radius::MD)
        .border_1()
        .border_color(style.border_active.opacity(0.6))
        .bg(style.surface)
        .child(segment("view-library", "Library", state.view == View::Library, true, Box::new(ShowLibrary)))
        .child(segment(
            "view-editor",
            "Editing",
            state.view == View::Editor,
            state.document.is_some(),
            Box::new(ShowEditor),
        ))
}

pub fn action_button(id: &'static str, icon: &'static [u8], action: impl Action) -> Button {
    Button::new(id)
        .icon(Icon::default().data(icon))
        .text_size(theme::FONT_SIZE)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}
