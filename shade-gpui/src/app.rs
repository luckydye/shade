//! Root view: owns the store entity, pumps core messages into it, routes
//! actions to it, and switches between the library and editor views.

use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use futures::StreamExt as _;
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity, FocusHandle, PromptLevel,
    Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui_component::{v_flex, ActiveTheme, Root};

use crate::actions::*;
use crate::core::{Core, HostMessage};
use crate::store::{Store, View};
use crate::theme;
use crate::views::layer_controls::LayerControls;
use crate::views::{editor, inspector::Inspector, library::LibraryView, toolbar};

pub struct ShadeApp {
    pub store: Entity<Store>,
    pub inspector: Entity<Inspector>,
    pub layer_controls: Entity<LayerControls>,
    pub library: Entity<LibraryView>,
    pub focus: FocusHandle,
    pub _pump: Task<()>,
    pub _subscriptions: Vec<Subscription>,
}

impl ShadeApp {
    pub fn new(
        core: Arc<Core>,
        mut messages: UnboundedReceiver<HostMessage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = cx.new(|cx| Store::new(core, cx));
        let inspector = cx.new(|cx| Inspector::new(store.clone(), window, cx));
        let layer_controls = cx.new(|cx| LayerControls::new(store.clone(), window, cx));
        let library = cx.new(|cx| LibraryView::new(store.clone(), window, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Messages are applied strictly in arrival order on the foreground.
        let pump = cx.spawn_in(window, async move |this, cx| {
            while let Some(message) = messages.next().await {
                let delivered = this.update_in(cx, |this, window, cx| {
                    this.deliver(message, window, cx)
                });
                if delivered.is_err() {
                    break;
                }
            }
        });
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe_in(&store, window, |_, store, window, cx| {
                crate::toasts::flush(&store, window, cx)
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                theme::apply(window.appearance(), Some(window), cx);
            }),
        ];
        Self {
            store,
            inspector,
            layer_controls,
            library,
            focus,
            _pump: pump,
            _subscriptions: subscriptions,
        }
    }

    pub fn deliver(&mut self, message: HostMessage, window: &mut Window, cx: &mut Context<Self>) {
        let HostMessage::ConfirmPairing { message, reply } = message else {
            self.store.update(cx, |store, cx| store.handle(message, cx));
            return;
        };
        let answer = window.prompt(PromptLevel::Info, &message, None, &["Pair", "Deny"], cx);
        cx.spawn(async move |_, _| {
            let pair = answer.await == Ok(0);
            // The core waits on this; it only goes away while quitting.
            let _ = reply.send(pair);
        })
        .detach();
    }

    pub fn open_window(core: Arc<Core>, messages: UnboundedReceiver<HostMessage>, cx: &mut App) {
        let bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.), px(600.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Shade".into()),
                appears_transparent: true,
                traffic_light_position: Some(toolbar::TRAFFIC_LIGHT_POSITION),
            }),
            // The toolbar drags the window itself (gpui-component TitleBar).
            app_owns_titlebar_drag: true,
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            theme::apply(window.appearance(), Some(window), cx);
            let view = cx.new(|cx| ShadeApp::new(core, messages, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("failed to open main window");
    }
}

impl Render for ShadeApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Evict replaced images from the sprite atlas before drawing the new frame.
        let drops = self
            .store
            .update(cx, |s, _| std::mem::take(&mut s.pending_drops));
        for old in drops {
            window
                .drop_image(old)
                .expect("failed to drop image from atlas");
        }

        let state = self.store.read(cx);
        let view = state.view;
        let body = match view {
            View::Library => self.library.clone().into_any_element(),
            View::Editor => {
                editor::render(&self.store, state, self.inspector.clone(), self.layer_controls.clone(), cx).into_any_element()
            }
        };
        let s = &self.store;
        v_flex()
            .id("shade")
            .size_full()
            .track_focus(&self.focus)
            .key_context(match view {
                View::Library => LIBRARY_CONTEXT,
                View::Editor => EDITOR_CONTEXT,
            })
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(theme::FONT_SIZE)
            .on_action(on(s, |s, _: &Open, cx| s.open(cx)))
            .on_action(on(s, |s, _: &Export, cx| s.export(cx)))
            .on_action(on(s, |s, _: &ShowLibrary, cx| s.show_library(cx)))
            .on_action(on(s, |s, _: &ShowEditor, cx| s.show_editor(cx)))
            .on_action(on(s, |s, _: &PrevImage, cx| s.step_image(-1, cx)))
            .on_action(on(s, |s, _: &NextImage, cx| s.step_image(1, cx)))
            .on_action(on(s, |s, _: &ZoomIn, cx| s.zoom_library(1, cx)))
            .on_action(on(s, |s, _: &ZoomOut, cx| s.zoom_library(-1, cx)))
            .on_action(on(s, |s, _: &SelectAll, cx| s.select_all(cx)))
            .on_action(on(s, |s, _: &PrevLibrary, cx| s.step_library(-1, cx)))
            .on_action(on(s, |s, _: &NextLibrary, cx| s.step_library(1, cx)))
            .on_action(on(s, |s, _: &ToggleSelection, cx| s.toggle_focused(cx)))
            .on_action(on(s, |s, _: &CancelSelection, cx| s.cancel_selection(cx)))
            .on_action(on(s, |s, _: &FocusLeft, cx| s.move_focus(-1, false, cx)))
            .on_action(on(s, |s, _: &FocusRight, cx| s.move_focus(1, false, cx)))
            .on_action(on(s, |s, _: &FocusUp, cx| s.move_focus(-1, true, cx)))
            .on_action(on(s, |s, _: &FocusDown, cx| s.move_focus(1, true, cx)))
            .on_action(on(s, |s, _: &OpenFocused, cx| s.open_focused(cx)))
            .on_action(on(s, |s, _: &PasteMedia, cx| s.paste_media(cx)))
            .on_action(on(s, |s, _: &ViewZoomIn, cx| s.zoom_view(1, cx)))
            .on_action(on(s, |s, _: &ViewZoomOut, cx| s.zoom_view(-1, cx)))
            .on_action(on(s, |s, _: &FitView, cx| s.fit_view(cx)))
            .on_action(on(s, |s, _: &Undo, _| s.undo()))
            .on_action(on(s, |s, _: &Redo, _| s.redo()))
            .on_action(on(s, |s, _: &CopyEdits, cx| s.copy_edits(cx)))
            .on_action(on(s, |s, _: &PasteEdits, cx| s.paste_edits(cx)))
            .on_action(on(s, |s, _: &DeleteLayer, cx| s.delete_layer(cx)))
            .child(toolbar::render(state, cx))
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .children(crate::views::status_panel::render(state, cx))
    }
}

/// Route an action to a method on the store.
pub fn on<A: 'static>(
    store: &Entity<Store>,
    f: impl Fn(&mut Store, &A, &mut Context<Store>) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |action, _, cx| store.update(cx, |s, cx| f(s, action, cx))
}
