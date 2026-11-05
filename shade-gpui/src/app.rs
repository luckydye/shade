//! Root view: owns the state entity, routes actions to it, and switches
//! between the library and editor views.

use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity, FocusHandle, Subscription,
    TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui_component::{v_flex, ActiveTheme, Root};

use crate::actions::*;
use crate::render_worker::RenderWorker;
use crate::state::{AppState, View};
use crate::theme;
use crate::views::{editor, inspector::Inspector, library, toolbar};

pub struct ShadeApp {
    pub state: Entity<AppState>,
    pub inspector: Entity<Inspector>,
    pub focus: FocusHandle,
    pub _subscriptions: Vec<Subscription>,
}

impl ShadeApp {
    pub fn new(worker: RenderWorker, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|_| AppState::new(worker));
        let inspector = cx.new(|cx| Inspector::new(state.clone(), window, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, window, cx| {
                theme::apply(window.appearance(), Some(window), cx);
            }),
        ];
        Self {
            state,
            inspector,
            focus,
            _subscriptions: subscriptions,
        }
    }

    pub fn open_window(worker: RenderWorker, cx: &mut App) {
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
            let view = cx.new(|cx| ShadeApp::new(worker, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("failed to open main window");
    }
}

impl Render for ShadeApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Evict replaced images from the sprite atlas before drawing the new frame.
        let drops = self
            .state
            .update(cx, |s, _| std::mem::take(&mut s.pending_drops));
        for old in drops {
            window
                .drop_image(old)
                .expect("failed to drop image from atlas");
        }

        let state = self.state.read(cx);
        let view = state.view;
        let body = match view {
            View::Library => library::render(&self.state, state, window, cx).into_any_element(),
            View::Editor => editor::render(state, self.inspector.clone(), cx).into_any_element(),
        };
        let s = &self.state;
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
            .on_action(on(s, |s, _: &PrevImage, cx| s.step_photo(-1, cx)))
            .on_action(on(s, |s, _: &NextImage, cx| s.step_photo(1, cx)))
            .on_action(on(s, |s, _: &ZoomIn, cx| s.zoom_library(1, cx)))
            .on_action(on(s, |s, _: &ZoomOut, cx| s.zoom_library(-1, cx)))
            .child(toolbar::render(state, cx))
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
    }
}

/// Route an action to a method on `AppState`.
pub fn on<A: 'static>(
    state: &Entity<AppState>,
    f: impl Fn(&mut AppState, &A, &mut Context<AppState>) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |action, _, cx| state.update(cx, |s, cx| f(s, action, cx))
}
