//! Window toolbar (port of `shade-ui/src/components/Toolbar.tsx`), drawn in
//! the transparent macOS titlebar via gpui-component's `TitleBar`.

use gpui::{div, point, prelude::*, px, Action, App, Pixels, Point};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, ActiveTheme, Disableable, Icon, Sizable, TitleBar};

use crate::actions::{Export, Open, Redo, ShowEditor, ShowLibrary, Undo};
use crate::store::{Store, View};
use crate::theme::{self, spacing, Style};

/// Height of `Toolbar.tsx`: 12px padding + 32px row + 12px padding.
pub const TOOLBAR_HEIGHT: Pixels = px(56.);
/// Tauri used `trafficLightPosition { x: 18, y: 26 }`; gpui centers the
/// buttons at `y + button_height / 2`, so this keeps them on the row's center.
pub const TRAFFIC_LIGHT_POSITION: Point<Pixels> = point(px(18.), px(21.));

pub const ICON_OPEN: &[u8] = include_bytes!("../../assets/icons/upload.svg");
pub const ICON_EXPORT: &[u8] = include_bytes!("../../assets/icons/save.svg");
pub const ICON_BACK: &[u8] = include_bytes!("../../assets/icons/back.svg");
pub const ICON_UNDO: &[u8] = include_bytes!("../../assets/icons/undo.svg");
pub const ICON_REDO: &[u8] = include_bytes!("../../assets/icons/redo.svg");

pub fn render(state: &Store, cx: &App) -> impl IntoElement {
    let style = cx.global::<Style>();
    let in_editor = state.view == View::Editor;
    let can_resume = state.view == View::Library && state.document.is_some();
    let can_undo = in_editor && state.stack.as_ref().is_some_and(|s| s.can_undo);
    let can_redo = in_editor && state.stack.as_ref().is_some_and(|s| s.can_redo);

    TitleBar::new()
        .h(TOOLBAR_HEIGHT)
        .bg(cx.theme().title_bar)
        .child(
            h_flex()
                .gap(spacing::XS4)
                .child(
                    action_button("back", ICON_BACK, ShowLibrary)
                        .tooltip("Back to library")
                        .disabled(!in_editor),
                )
                .child(
                    action_button("undo", ICON_UNDO, Undo)
                        .tooltip("Undo")
                        .disabled(!can_undo),
                )
                .child(
                    action_button("redo", ICON_REDO, Redo)
                        .tooltip("Redo")
                        .disabled(!can_redo),
                ),
        )
        .child(
            div().flex_1().min_w_0().flex().justify_center().child(
                Button::new("status")
                    .ghost()
                    .small()
                    .label(state.status_text())
                    .text_color(style.text_muted)
                    .disabled(!can_resume)
                    .on_click(|_, window, cx| window.dispatch_action(ShowEditor.boxed_clone(), cx)),
            ),
        )
        .child(
            h_flex()
                .gap(spacing::XS4)
                .pr(spacing::XS2)
                .child(
                    action_button("export", ICON_EXPORT, Export)
                        .primary()
                        .label("Export")
                        .disabled(state.document.is_none()),
                )
                .child(action_button("open", ICON_OPEN, Open).label("Open")),
        )
}

pub fn action_button(id: &'static str, icon: &'static [u8], action: impl Action) -> Button {
    Button::new(id)
        .small()
        .icon(Icon::default().data(icon))
        .text_size(theme::FONT_SIZE)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}
