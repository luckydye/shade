//! Toasts (port of `components/Toast.tsx` + `utils/toast.ts`): the store
//! collects messages, the root view shows them as gpui-component
//! notifications at the top center of the window.

use gpui::{Anchor, App, Context, Entity, SharedString, Window};
use gpui_component::notification::{Notification, NotificationType};
use gpui_component::WindowExt;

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
        let notification = Notification::new()
            .message(toast.message)
            .with_type(toast.kind)
            .placement(Anchor::TopCenter);
        window.push_notification(notification, cx);
    }
}
