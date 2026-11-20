//! Root view: owns the store entity, pumps core messages into it, routes
//! actions to it, and switches between the library and editor views.

use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use futures::StreamExt as _;
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity,
    FocusHandle, PromptLevel, Subscription, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_component::{v_flex, ActiveTheme, Root};

use crate::actions::*;
use crate::views::inspector::PANEL_INSET_PX;
use crate::views::layer_controls::LayerControls;
use crate::views::media_panels::COLLECTION_SIDEBAR_WIDTH;
use crate::views::media_strip::{MediaStrip, STRIP_WIDTH};
use crate::views::{editor, inspector::Inspector, library::LibraryView, toolbar};
use shade_gpui::core::{Core, HostMessage};
use shade_gpui::store::{Store, View};
use shade_gpui::theme;
use shade_gpui::transition::{stacked_views, Morph, TransitionFrame, ViewTransitions};

/// How far the library sidebar slides out to the left while it morphs.
pub const SIDEBAR_SLIDE: f32 = 24.;

pub struct ShadeApp {
    pub store: Entity<Store>,
    pub inspector: Entity<Inspector>,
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
        let inspector = cx.new(|cx| Inspector::new(store.clone(), window, cx));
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
            cx.observe_in(&store, window, |_, store, window, cx| {
                shade_gpui::toasts::flush(&store, window, cx)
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
                self.layer_controls.clone(),
                cx,
            )
            .into_any_element()
        });
        let style = cx.global::<theme::Style>();
        let body = stacked_views(library, editor, frame, style.canvas_bg)
            .children(frame.morph.map(|morph| morph_surface(morph, style)));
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
            .on_action(on(s, |s, _: &PasteMedia, cx| {
                s.paste_media(false, cx);
            }))
            .on_action(on(s, |s, _: &ViewZoomIn, cx| s.zoom_view(1, cx)))
            .on_action(on(s, |s, _: &ViewZoomOut, cx| s.zoom_view(-1, cx)))
            .on_action(on(s, |s, _: &FitView, cx| s.fit_view(cx)))
            .on_action(on(s, |s, _: &Undo, _| s.undo()))
            .on_action(on(s, |s, _: &Redo, _| s.redo()))
            .on_action(on(s, |s, _: &CopyEdits, cx| s.copy_edits(cx)))
            .on_action(on(s, |s, _: &PasteEdits, cx| s.paste_edits(cx)))
            .on_action(on(s, |s, _: &DeleteLayer, cx| s.delete_layer(cx)))
            .child(toolbar::render(state, &self.store, cx))
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .children(crate::views::status_panel::render(state, cx))
    }
}

impl ShadeApp {
    /// The frame to draw for `view`: a change starts a transition.
    pub fn transition_frame(
        &mut self,
        view: View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TransitionFrame {
        let (frame, running) = self.transitions.frame(view);
        // The sidebar slides out to the left as it morphs into the strip,
        // and back in from the left on the way back.
        let sidebar_shift = frame.morph.map_or(0., |morph| -SIDEBAR_SLIDE * morph.at);
        let moved = self.store.update(cx, |s, _| {
            s.set_viewport_frozen(running);
            std::mem::replace(&mut s.library_sidebar_shift, sidebar_shift)
                != sidebar_shift
        });
        if moved {
            self.library.update(cx, |_, cx| cx.notify());
        }
        if running {
            window.request_animation_frame();
        }
        frame
    }
}

/// The surface between the library sidebar's and the photo strip's place,
/// size and corners (both share the library background).
pub fn morph_surface(morph: Morph, style: &theme::Style) -> impl IntoElement {
    let lerp = |from: f32, to: f32| from + (to - from) * morph.at;
    let inset = px(lerp(0., PANEL_INSET_PX));
    div()
        .absolute()
        .left(inset)
        .top(inset)
        .bottom(inset)
        .w(px(lerp(COLLECTION_SIDEBAR_WIDTH, STRIP_WIDTH)))
        .rounded(px(lerp(0., f32::from(theme::radius::LG))))
        .border_1()
        .border_color(style.panel_border)
        .bg(style.surface_background)
        .opacity(morph.opacity)
}

/// Route an action to a method on the store.
pub fn on<A: 'static>(
    store: &Entity<Store>,
    f: impl Fn(&mut Store, &A, &mut Context<Store>) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |action, _, cx| store.update(cx, |s, cx| f(s, action, cx))
}
