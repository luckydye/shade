//! Root view: owns the store entity, pumps core messages into it, routes
//! actions to it, and switches between the library and editor views.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedReceiver;
use futures::StreamExt as _;
use gpui::{
    div, ease_out_quint, prelude::*, px, size, AnyElement, App, Bounds, Context, Entity,
    FocusHandle, PromptLevel, Subscription, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_component::{v_flex, ActiveTheme, Root};

use crate::actions::*;
use crate::core::{Core, HostMessage};
use crate::store::{Store, View};
use crate::theme;
use crate::views::inspector::PANEL_INSET_PX;
use crate::views::layer_controls::LayerControls;
use crate::views::media_panels::COLLECTION_SIDEBAR_WIDTH;
use crate::views::media_strip::{MediaStrip, STRIP_WIDTH};
use crate::views::{editor, inspector::Inspector, library::LibraryView, toolbar};

/// Library ↔ editor switch: the editor is a card stacked on the library that
/// zooms in from an inset (and back out), while the library first nudges up
/// (anticipation), then recedes and dims. The editor keeps showing its last
/// preview scaled while the card resizes (see `Store::viewport_frozen`).
pub const OPEN_DURATION: Duration = Duration::from_millis(340);
pub const CLOSE_DURATION: Duration = Duration::from_millis(260);
/// Share of the open spent on the library's anticipation before the card moves.
pub const ANTICIPATION: f32 = 0.16;
pub const ANTICIPATION_RISE: f32 = 4.;
pub const LIBRARY_SINK: f32 = 10.;
pub const CARD_INSET: f32 = 48.;
pub const CARD_RADIUS: f32 = 16.;
pub const LIBRARY_DIM: f32 = 0.5;
/// How far the library sidebar slides out to the left while it morphs.
pub const SIDEBAR_SLIDE: f32 = 24.;

/// One frame of a switch (or the resting state).
#[derive(Clone, Copy, PartialEq)]
pub struct TransitionFrame {
    /// Vertical offset of the library, or `None` when it is hidden.
    pub library_y: Option<f32>,
    pub editor: Option<Card>,
    pub dim: f32,
    /// The library sidebar morphing into the editor's photo strip.
    pub morph: Option<Morph>,
}

/// Shared surface between the library sidebar (`at` 0) and the photo strip
/// (`at` 1). It covers both while their contents swap underneath.
#[derive(Clone, Copy, PartialEq)]
pub struct Morph {
    pub at: f32,
    pub opacity: f32,
}

/// Fade the morph in over the first `fade_in` and out over the last 30% of a switch.
pub fn morph_opacity(t: f32, fade_in: f32) -> f32 {
    (t / fade_in).min(1.) * ((1. - t) / 0.3).min(1.)
}

/// The editor card: inset from the full view (0 = full size) and opacity.
#[derive(Clone, Copy, PartialEq)]
pub struct Card {
    pub inset: f32,
    pub opacity: f32,
}

impl TransitionFrame {
    pub fn resting(view: View) -> Self {
        match view {
            View::Library => Self {
                library_y: Some(0.),
                editor: None,
                dim: 0.,
                morph: None,
            },
            View::Editor => Self {
                library_y: None,
                editor: Some(Card {
                    inset: 0.,
                    opacity: 1.,
                }),
                dim: 0.,
                morph: None,
            },
        }
    }

    /// Opening the editor at progress `t` (0..=1).
    pub fn opening(t: f32) -> Self {
        let library_y = if t < ANTICIPATION {
            -ANTICIPATION_RISE * ease_out_cubic(t / ANTICIPATION)
        } else {
            let p = ease_in_out_cubic((t - ANTICIPATION) / (1. - ANTICIPATION));
            -ANTICIPATION_RISE + (ANTICIPATION_RISE + LIBRARY_SINK) * p
        };
        // The card starts halfway through the anticipation.
        let p = ((t - ANTICIPATION * 0.5) / (1. - ANTICIPATION * 0.5)).max(0.);
        let zoom = ease_out_quint()(p);
        Self {
            library_y: Some(library_y),
            editor: (p > 0.).then_some(Card {
                inset: CARD_INSET * (1. - zoom),
                opacity: (p / 0.35).min(1.),
            }),
            dim: LIBRARY_DIM * ease_out_cubic(t),
            morph: Some(Morph {
                at: zoom,
                opacity: morph_opacity(t, 0.15),
            }),
        }
    }

    /// Closing the editor at progress `t` (0..=1): the card shrinks away,
    /// accelerating, gone by 60%; the library comes back up.
    pub fn closing(t: f32) -> Self {
        let p = (t / 0.6).min(1.);
        let shrink = p * p * p;
        Self {
            library_y: Some(LIBRARY_SINK * (1. - ease_out_cubic(t))),
            editor: (p < 1.).then_some(Card {
                inset: CARD_INSET * shrink,
                opacity: 1. - p,
            }),
            dim: LIBRARY_DIM * (1. - ease_out_cubic(t)),
            // Covers the photo strip almost at once, so it leaves quickly.
            morph: Some(Morph {
                at: 1. - ease_in_out_cubic(t),
                opacity: morph_opacity(t, 0.06),
            }),
        }
    }
}

pub fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}

/// A running switch away from `from`.
pub struct ViewTransition {
    pub from: View,
    pub started: Instant,
}

pub struct ShadeApp {
    pub store: Entity<Store>,
    pub inspector: Entity<Inspector>,
    pub layer_controls: Entity<LayerControls>,
    pub library: Entity<LibraryView>,
    pub media_strip: Entity<MediaStrip>,
    /// View shown by the last render; a change starts `transition`.
    pub shown_view: View,
    pub transition: Option<ViewTransition>,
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
                let delivered = this
                    .update_in(cx, |this, window, cx| this.deliver(message, window, cx));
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
            media_strip,
            shown_view: View::Library,
            transition: None,
            focus,
            _pump: pump,
            _subscriptions: subscriptions,
        }
    }

    pub fn deliver(
        &mut self,
        message: HostMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let HostMessage::ConfirmPairing { message, reply } = message else {
            self.store.update(cx, |store, cx| store.handle(message, cx));
            return;
        };
        let answer =
            window.prompt(PromptLevel::Info, &message, None, &["Pair", "Deny"], cx);
        cx.spawn(async move |_, _| {
            let pair = answer.await == Ok(0);
            // The core waits on this; it only goes away while quitting.
            let _ = reply.send(pair);
        })
        .detach();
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
        let body = stacked_views(library, editor, frame, cx.global::<theme::Style>());
        let s = &self.store;
        // Keep content clear of the notch, home indicator and keyboard (zero on desktop).
        let insets = window.insets().effective();
        v_flex()
            .id("shade")
            .size_full()
            .pt(insets.top)
            .pr(insets.right)
            .pb(insets.bottom)
            .pl(insets.left)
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
        if view != self.shown_view {
            self.transition = Some(ViewTransition {
                from: self.shown_view,
                started: Instant::now(),
            });
            self.shown_view = view;
        }
        let Some(transition) = &self.transition else {
            return TransitionFrame::resting(view);
        };
        let duration = match transition.from {
            View::Library => OPEN_DURATION,
            View::Editor => CLOSE_DURATION,
        };
        let t = transition.started.elapsed().as_secs_f32() / duration.as_secs_f32();
        let running = t < 1.;
        let frame = match (running, transition.from) {
            (false, _) => TransitionFrame::resting(view),
            (true, View::Library) => TransitionFrame::opening(t),
            (true, View::Editor) => TransitionFrame::closing(t),
        };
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
        } else {
            self.transition = None;
        }
        frame
    }
}

/// The library (offset by `frame.library_y`) with the editor card on top,
/// inset and faded as `frame` says; the library dims under the card.
pub fn stacked_views(
    library: Option<AnyElement>,
    editor: Option<AnyElement>,
    frame: TransitionFrame,
    style: &theme::Style,
) -> impl IntoElement {
    let background = style.canvas_bg;
    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .children(
            library.zip(frame.library_y).map(|(library, y)| {
                div().absolute().size_full().top(px(y)).child(library)
            }),
        )
        .when(frame.dim > 0., |stack| {
            stack.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::black().opacity(frame.dim)),
            )
        })
        .children(editor.zip(frame.editor).map(|(editor, card)| {
            let corner = CARD_RADIUS * (card.inset / CARD_INSET).min(1.);
            div()
                .absolute()
                .inset(px(card.inset))
                .rounded(px(corner))
                .overflow_hidden()
                .bg(background)
                .opacity(card.opacity)
                .when(card.inset > 0., |card| card.shadow_lg())
                .child(editor)
        }))
        .children(frame.morph.map(|morph| morph_surface(morph, style)))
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
