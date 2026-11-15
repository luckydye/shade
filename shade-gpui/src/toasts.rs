//! Toasts (port of `components/Toast.tsx` + `utils/toast.ts`): the store
//! collects messages, the root view shows them as gpui-component
//! notifications at the top center of the window.

use gpui::{
    div, Anchor, App, Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    Window,
};
use gpui_component::notification::{Notification, NotificationType};
use gpui_component::{h_flex, ActiveTheme, Icon, IconName, WindowExt};

use crate::store::Store;

pub struct Toast {
    pub kind: NotificationType,
    pub message: SharedString,
}

impl Store {
    /// Show a toast. Every failed core call ends up here so it is visible.
    pub fn notify(
        &mut self,
        kind: NotificationType,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.pending_toasts.push(Toast {
            kind,
            message: message.into(),
        });
        cx.notify();
    }
}

/// Move the store's pending toasts into the window's notification layer.
pub fn flush(store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    let toasts = store.update(cx, |s, _| std::mem::take(&mut s.pending_toasts));
    for toast in toasts {
        // gpui-component pins the type icon at a fixed offset that does not
        // match our font size, so icon and message are laid out here instead.
        let notification = Notification::new()
            .content(move |_, _, cx| {
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(icon(toast.kind, cx))
                    .child(div().text_sm().child(toast.message.clone()))
                    .into_any_element()
            })
            .placement(Anchor::TopCenter);
        window.push_notification(notification, cx);
    }
}

fn icon(kind: NotificationType, cx: &App) -> Icon {
    let theme = cx.theme();
    match kind {
        NotificationType::Info => Icon::new(IconName::Info).text_color(theme.info),
        NotificationType::Success => {
            Icon::new(IconName::CircleCheck).text_color(theme.success)
        }
        NotificationType::Warning => {
            Icon::new(IconName::TriangleAlert).text_color(theme.warning)
        }
        NotificationType::Error => Icon::new(IconName::CircleX).text_color(theme.danger),
    }
}
