//! Root view: owns the store entity, pumps core messages into it, routes
//! actions to it, and switches between the library and editor views. It also
//! owns where the inspector lives, including its own window.

use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use futures::StreamExt as _;
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity, FocusHandle, MouseMoveEvent,
    PromptLevel, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};
use gpui_component::{v_flex, ActiveTheme, Root, TitleBar};

use crate::actions::*;
use crate::views::inspector::{
    window_size, Inspector, InspectorDock, InspectorEvent, BOTTOM_DOCK_HEIGHT_PX,
    INSPECTOR_WIDTH,
};
use crate::views::layer_controls::LayerControls;
use crate::views::media_strip::MediaStrip;
use crate::views::{editor, library::LibraryView, toolbar};
use shade_gpui::core::{Core, HostMessage};
use shade_gpui::store::{Store, View, ViewportChanged};
use shade_gpui::theme;
use shade_gpui::transition::{stacked_views, TransitionFrame, ViewTransitions};

pub struct ShadeApp {
    pub store: Entity<Store>,
    /// The inspector in use: in this window, or in its own (see `inspector_window`).
    pub inspector: Entity<Inspector>,
    pub inspector_events: Subscription,
    /// Where the inspector goes in this window: back here when its own
    /// window closes.
    pub docked: InspectorDock,
    pub inspector_window: Option<WindowHandle<Root>>,
    pub layer_controls: Entity<LayerControls>,
    pub library: Entity<LibraryView>,
    pub media_strip: Entity<MediaStrip>,
    pub transitions: ViewTransitions,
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
        let docked = InspectorDock::Right;
        let inspector = cx.new(|cx| Inspector::new(store.clone(), docked, window, cx));
        let inspector_events = cx.subscribe_in(&inspector, window, Self::inspector_event);
        let layer_controls = cx.new(|cx| LayerControls::new(store.clone(), window, cx));
        let library = cx.new(|cx| LibraryView::new(store.clone(), window, cx));
        let media_strip = cx.new(|cx| MediaStrip::new(store.clone(), cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Messages are applied strictly in arrival order on the foreground.
        let pump = cx.spawn_in(window, async move |this, cx| {
            while let Some(message) = messages.next().await {
                let delivered = this.update_in(cx, |this, window, cx| {
                    let mut ask = |message: &str, answers: &[&str], cx: &mut App| {
                        window.prompt(PromptLevel::Info, message, None, answers, cx)
                    };
                    shade_gpui::store::deliver(&this.store, message, &mut ask, cx)
                });
                if delivered.is_err() {
                    break;
                }
            }
        });
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            // The canvas and its chrome render here; the cached panels stay.
            cx.subscribe(&store, |_, _, _: &ViewportChanged, cx| cx.notify()),
            cx.observe_in(&store, window, |_, store, window, cx| {
                shade_gpui::toasts::flush(&store, window, cx)
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                theme::apply(window.appearance(), Some(window), cx);
            }),
            // The inspector's window goes with the main one.
            cx.on_release(|this, cx| {
                if let Some(handle) = this.inspector_window.take() {
                    handle
                        .update(cx, |_, window, _| window.remove_window())
                        .expect("inspector window is open");
                }
            }),
        ];
        Self {
            store,
            inspector,
            inspector_events,
            docked,
            inspector_window: None,
            layer_controls,
            library,
            media_strip,
            transitions: ViewTransitions::new(),
            focus,
            _pump: pump,
            _subscriptions: subscriptions,
        }
    }

    pub fn open_window(
        core: Arc<Core>,
        messages: UnboundedReceiver<HostMessage>,
        cx: &mut App,
    ) {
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
            // Edits made in the inspector's own window play here: no 30 fps
            // cap while that window is the active one.
            inactive_frame_interval: None,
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
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Evict replaced images from the sprite atlas before drawing the new frame.
        let drops = self
            .store
            .update(cx, |s, _| std::mem::take(&mut s.pending_drops));
        for old in drops {
            window
                .drop_image(old)
                .expect("failed to drop image from atlas");
        }

        let view = self.store.read(cx).view;
        let frame = self.transition_frame(view, window, cx);
        let state = self.store.read(cx);
        let library = frame
            .library_y
            .map(|_| self.library.clone().into_any_element());
        let editor = frame.editor.map(|_| {
            editor::render(
                &self.store,
                state,
                self.media_strip.clone(),
                self.inspector.clone(),
                self.inspector.read(cx).dock,
                self.layer_controls.clone(),
                cx,
            )
            .into_any_element()
        });
        let style = cx.global::<theme::Style>();
        let body = stacked_views(library, editor, frame, style.canvas_bg);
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
            .on_mouse_move(cx.listener(Self::take_key_from_inspector_window))
            .map(|root| on_editor_actions(root, s))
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
            .on_action(on(s, |s, _: &PasteMedia, cx| {
                s.paste_media(None, cx);
            }))
            .child(toolbar::render(state, &self.store, cx))
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .children(crate::views::status_panel::render(state, cx))
    }
}

impl ShadeApp {
    pub fn inspector_event(
        &mut self,
        _: &Entity<Inspector>,
        event: &InspectorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InspectorEvent::Dock(dock) => self.dock_inspector(*dock, window, cx),
            InspectorEvent::WindowClosed => {
                // The window is already going away: only forget it.
                self.inspector_window
                    .take()
                    .expect("a closed inspector window was open");
                self.dock_inspector(self.docked, window, cx);
            }
        }
    }

    /// Move the inspector to `dock`. Between windows it is rebuilt in the
    /// target window, keeping the user's tab and folded sections.
    pub fn dock_inspector(
        &mut self,
        dock: InspectorDock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.inspector.read(cx).dock;
        if !matches!(dock, InspectorDock::Window { .. }) {
            self.docked = dock;
        }
        let inspector = match (current, dock) {
            (current, dock) if current == dock => return,
            (InspectorDock::Window { .. }, InspectorDock::Window { .. }) => {
                panic!("the inspector window changes its own layout")
            }
            (_, InspectorDock::Window { horizontal }) => {
                self.open_inspector_window(horizontal, window, cx)
            }
            (InspectorDock::Window { .. }, dock) => {
                if let Some(handle) = self.inspector_window.take() {
                    handle
                        .update(cx, |_, window, _| window.remove_window())
                        .expect("inspector window is open");
                }
                let store = self.store.clone();
                cx.new(|cx| Inspector::new(store, dock, window, cx))
            }
            _ => {
                self.inspector
                    .update(cx, |inspector, cx| inspector.set_dock(dock, cx));
                cx.notify();
                return;
            }
        };
        let previous = self.inspector.clone();
        inspector.update(cx, |inspector, cx| {
            inspector.adopt_view_state(previous.read(cx))
        });
        self.inspector_events =
            cx.subscribe_in(&inspector, window, Self::inspector_event);
        self.inspector = inspector;
        cx.notify();
    }

    /// Open the inspector in a window of its own, above `main`, and return it.
    pub fn open_inspector_window(
        &mut self,
        horizontal: bool,
        #[allow(unused_variables)] main: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Inspector> {
        #[cfg(target_os = "windows")]
        let owner = crate::window_owner::hwnd(main);
        let bounds = Bounds::centered(None, window_size(horizontal), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Short enough for the horizontal layout.
            window_min_size: Some(size(INSPECTOR_WIDTH, px(BOTTOM_DOCK_HEIGHT_PX))),
            // Drawn by the inspector's header (gpui-component TitleBar), like
            // the main window's toolbar; the title still names it in the
            // taskbar and window switcher.
            titlebar: Some(TitlebarOptions {
                title: Some("Adjustments".into()),
                ..TitleBar::title_bar_options()
            }),
            app_owns_titlebar_drag: true,
            // A tool palette that stays above the main window. Windows has no
            // floating kind: there the main window becomes its owner instead.
            kind: WindowKind::Floating,
            // The scopes follow edits made in the main window.
            inactive_frame_interval: None,
            ..Default::default()
        };
        let store = self.store.clone();
        let mut opened = None;
        let handle = cx
            .open_window(options, |window, cx| {
                theme::apply(window.appearance(), Some(window), cx);
                #[cfg(target_os = "windows")]
                crate::window_owner::set_owner(window, owner);
                let dock = InspectorDock::Window { horizontal };
                let inspector = cx.new(|cx| Inspector::new(store, dock, window, cx));
                let closing = inspector.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    closing.update(cx, |_, cx| cx.emit(InspectorEvent::WindowClosed));
                    true
                });
                let focus = inspector.read(cx).focus.clone();
                window.focus(&focus, cx);
                opened = Some(inspector.clone());
                cx.new(|cx| Root::new(inspector, window, cx))
            })
            .expect("failed to open the inspector window");
        self.inspector_window = Some(handle);
        opened.expect("the inspector window built its inspector")
    }

    /// macOS sends trackpad gestures (pinch) only to the key window: when the
    /// pointer comes over this window while the inspector's window is key,
    /// make this one key. While another app is active neither window is key,
    /// so this never steals focus from it.
    pub fn take_key_from_inspector_window(
        &mut self,
        _: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Elsewhere the pointer, not key status, decides where input goes.
        if !cfg!(target_os = "macos") {
            return;
        }
        let Some(handle) = self.inspector_window else {
            return;
        };
        if window.is_window_active() {
            return;
        }
        let inspector_key = handle
            .update(cx, |_, window, _| window.is_window_active())
            .expect("inspector window is open");
        if inspector_key {
            window.activate_window();
        }
    }

    /// The frame to draw for `view`: a change starts a transition.
    pub fn transition_frame(
        &mut self,
        view: View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TransitionFrame {
        let (frame, running) = self.transitions.frame(view);
        self.store.update(cx, |s, _| s.set_viewport_frozen(running));
        if running {
            window.request_animation_frame();
        }
        frame
    }
}
