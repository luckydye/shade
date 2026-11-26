//! Floating background-progress panels in the bottom-right corner (port of
//! `components/StatusPanel.tsx`): library sync / indexing, thumbnail
//! generation and batch export.

use gpui::{div, prelude::*, px, App};
use gpui_component::progress::Progress;
use gpui_component::{h_flex, v_flex, Icon, IconName};

use shade_gpui::status::Progress as ProgressState;
use shade_gpui::store::Store;
use shade_gpui::theme::{radius, spacing, Style};

pub fn render(state: &Store, cx: &App) -> Option<impl IntoElement> {
    let panels = state.progress.panels();
    let syncing = state.media.sync.is_some() || state.media.sync_library.is_some();
    let failure = (!syncing)
        .then(|| state.sync_failure())
        .flatten()
        .map(|(library, error)| (state.library_name(library), error.clone()));
    if panels.is_empty() && failure.is_none() {
        return None;
    }
    let style = cx.global::<Style>();
    Some(
        v_flex()
            .absolute()
            .bottom(spacing::XS2)
            .right(spacing::XS2)
            .w(px(320.))
            .gap(spacing::XS4)
            .children(
                failure.map(|(library, error)| failure_panel(library, error, style)),
            )
            .children(
                panels
                    .into_iter()
                    .map(|(title, progress)| panel(title, progress, style)),
            ),
    )
}

/// A sync that keeps failing: the library, the error and the retry policy.
fn failure_panel(library: String, error: String, style: &Style) -> impl IntoElement {
    v_flex()
        .gap(spacing::XS5)
        .rounded(radius::LG)
        .border_1()
        .border_color(style.border_danger)
        .bg(style.surface_header.opacity(0.92))
        .shadow_lg()
        .px(spacing::XS3)
        .py(spacing::XS4)
        .child(
            h_flex()
                .justify_between()
                .gap(spacing::XS3)
                .child(
                    h_flex()
                        .items_center()
                        .gap(spacing::XS5)
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .text_color(style.text_danger),
                        )
                        .child(div().text_color(style.text_danger).child("Sync Failed")),
                )
                .child(div().text_color(style.text_faint).child(library)),
        )
        .child(
            div()
                .text_color(style.text_muted)
                .line_clamp(3)
                .child(error),
        )
        .child(
            div()
                .text_color(style.text_faint)
                .child("Retrying automatically"),
        )
}

pub fn panel(
    title: &'static str,
    progress: &ProgressState,
    style: &Style,
) -> impl IntoElement {
    let known = progress.total > 0;
    let count = if known {
        format!("{}/{}", progress.completed, progress.total)
    } else {
        format!("{} indexed", progress.completed)
    };
    let percent = if known {
        progress.completed as f32 / progress.total as f32 * 100.
    } else {
        0.
    };
    v_flex()
        .gap(spacing::XS5)
        .rounded(radius::LG)
        .border_1()
        .border_color(style.border)
        .bg(style.surface_header.opacity(0.92))
        .shadow_lg()
        .px(spacing::XS3)
        .py(spacing::XS4)
        .child(
            h_flex()
                .justify_between()
                .gap(spacing::XS3)
                .text_color(style.text)
                .child(title)
                .child(div().text_color(style.text_faint).child(count)),
        )
        .children(progress.current_name.clone().map(|name| {
            div()
                .text_color(style.text_faint)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(name)
        }))
        .child(
            Progress::new(title)
                .color(style.border_active)
                // Nothing is done yet, and a large S3 scan may spend a while
                // listing (or waiting for its first HEAD): keep it moving
                // rather than showing a bar frozen at 0%.
                .loading(!known || progress.completed == 0)
                .value(percent),
        )
}
