//! Window toolbar (port of `shade-web/src/ui/components/Toolbar.tsx`), drawn in
//! the transparent macOS titlebar via gpui-component's `TitleBar`.

use gpui::{
    div, point, prelude::*, px, Action, AnyElement, App, Entity, FontWeight, Pixels, Point,
    SharedString,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::spinner::Spinner;
use gpui_component::{
    h_flex, ActiveTheme, Disableable, Icon, IconName, Sizable, TitleBar,
};

use crate::actions::{Export, Open};
use shade_gpui::icons::{ICON_EXPORT, ICON_OPEN};
use shade_gpui::store::{Store, View};
use shade_gpui::theme::{self, radius, spacing, Style};

/// Same compact height on every platform.
pub const TOOLBAR_HEIGHT: Pixels = px(40.);
/// Height of a breadcrumb; with the 4px the bar's left padding allows for it
/// keeps 6px of air above and below.
const SEGMENT_HEIGHT: Pixels = px(24.);
/// Traffic lights at x 18 on the toolbar row; gpui centers the 14px
/// buttons at `y + button_height / 2`, so this keeps them on the row's center.
pub const TRAFFIC_LIGHT_POSITION: Point<Pixels> = point(px(18.), px(13.));

pub fn render(state: &Store, store: &Entity<Store>, cx: &App) -> impl IntoElement {
    let style = cx.global::<Style>();
    // Show a reindex or sync in the title bar, where the library view is
    // looked at; the status panel alone is easy to miss.
    let progress: Option<SharedString> = if state.view == View::Library {
        state
            .progress
            .sync
            .as_ref()
            .map(|progress| ("Syncing Library", progress))
            .or_else(|| {
                state
                    .progress
                    .scan
                    .as_ref()
                    .map(|(_, progress)| ("Indexing Library", progress))
            })
            .map(|(title, progress)| {
                let count = match progress.total {
                    0 => progress.completed.to_string(),
                    total => format!("{}/{}", progress.completed, total),
                };
                format!("{title} · {count}").into()
            })
    } else {
        None
    };
    let sync = (state.view == View::Library)
        .then(|| state.sync_status())
        .flatten();
    let center: AnyElement = match (progress, sync) {
        (Some(text), _) => div()
            .flex()
            .items_center()
            .gap_2()
            .child(Spinner::new().xsmall().color(style.text_muted))
            .child(text)
            .into_any_element(),
        (None, Some((text, failed))) => div()
            .flex()
            .items_center()
            .gap_2()
            .children(
                failed.then(|| {
                    Icon::new(IconName::TriangleAlert).text_color(style.text_danger)
                }),
            )
            .child(
                div()
                    .when(failed, |text| text.text_color(style.text_danger))
                    .child(text),
            )
            .into_any_element(),
        (None, None) => div().child(state.status_text()).into_any_element(),
    };

    TitleBar::new()
        .h(TOOLBAR_HEIGHT)
        // Without traffic lights the switch sits as far from the left edge as
        // from the top and bottom.
        .when(!cfg!(target_os = "macos"), |bar| {
            bar.pl((TOOLBAR_HEIGHT - SEGMENT_HEIGHT - px(4.)) / 2.)
        })
        .bg(cx.theme().title_bar)
        .child(view_switch(state, store, style))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .truncate()
                .text_color(style.text_muted)
                .child(center),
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

/// Breadcrumbs of the views: "Library", then the open image's name once one
/// is open. The crumb of the shown view is current; the other switches to it.
pub fn view_switch(
    state: &Store,
    store: &Entity<Store>,
    style: &Style,
) -> impl IntoElement {
    let to_library = store.clone();
    let to_editor = store.clone();
    let image = state.document.as_ref().map(|_| {
        state
            .selected_artboard()
            .map_or_else(|| "Untitled".into(), |artboard| artboard.title.clone())
    });
    h_flex()
        .id("view-switch")
        // The title bar is a window-drag region: on Windows a press there is the OS's
        // (it starts a window move and the click never lands) unless something on top
        // blocks the hit test.
        .occlude()
        .min_w_0()
        .gap(px(2.))
        // Elsewhere the title bar's left padding places it (see `render`).
        .when(cfg!(target_os = "macos"), |switch| switch.ml(spacing::XS2))
        .child(crumb(
            style,
            "crumb-library",
            "Library".into(),
            state.view == View::Library,
            move |cx| to_library.update(cx, |s, cx| s.show_library(cx)),
        ))
        .children(image.map(|name| {
            h_flex()
                .min_w_0()
                .gap(px(2.))
                .child(
                    // Centred on the lowercase letters the crumbs read by,
                    // which sit lower than the middle of their line box.
                    div().relative().top(px(1.5)).child(
                        Icon::new(IconName::ChevronRight)
                            .size(px(14.))
                            .text_color(style.text_faint),
                    ),
                )
                .child(crumb(
                    style,
                    "crumb-image",
                    name,
                    state.view == View::Editor,
                    move |cx| to_editor.update(cx, |s, cx| s.show_editor(cx)),
                ))
        }))
}

/// One breadcrumb: the current one is plain text, the others are links.
fn crumb(
    style: &Style,
    id: &'static str,
    label: gpui::SharedString,
    current: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let style = *style;
    div()
        .id(id)
        .h(SEGMENT_HEIGHT)
        .min_w_0()
        .max_w(px(280.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(radius::XS4)
        .font_weight(FontWeight::MEDIUM)
        .child(div().truncate().child(label))
        .map(|crumb| {
            if current {
                crumb.text_color(style.text)
            } else {
                crumb
                    .cursor_pointer()
                    .text_color(style.text_muted)
                    .hover(|crumb| crumb.bg(style.surface_hover).text_color(style.text))
                    .on_click(move |_, _, cx| on_click(cx))
            }
        })
}

pub struct Segment {
    pub id: &'static str,
    pub label: &'static str,
    pub selected: bool,
    pub enabled: bool,
    pub on_click: Box<dyn Fn(&mut App)>,
}

/// Segmented switch: flush segments, the selected one raised.
pub fn segmented(
    style: &Style,
    height: Pixels,
    segments: impl IntoIterator<Item = Segment>,
) -> gpui::Div {
    let style = *style;
    h_flex()
        .p(px(2.))
        .gap(px(2.))
        .rounded(radius::SM)
        .bg(style.surface)
        .children(segments.into_iter().map(move |segment| {
            let Segment {
                id,
                label,
                selected,
                enabled,
                on_click,
            } = segment;
            div()
                .id(id)
                .h(height)
                .px(px(10.))
                // Segments share the width of a stretched switch.
                .flex_grow(1.)
                .flex()
                .items_center()
                .justify_center()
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
                        .hover(|segment| {
                            segment.bg(style.surface_hover).text_color(style.text)
                        }),
                    (false, false) => segment.text_color(style.text_faint.opacity(0.6)),
                })
                .child(label)
                .when(enabled && !selected, |segment| {
                    segment.on_click(move |_, _, cx| on_click(cx))
                })
        }))
}

pub fn action_button(
    id: &'static str,
    icon: &'static [u8],
    action: impl Action,
) -> Button {
    Button::new(id)
        .icon(Icon::default().data(icon))
        .text_size(theme::FONT_SIZE)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}
