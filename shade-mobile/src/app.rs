//! Root view: owns the store entity, pumps core messages into it and shows
//! the library or the editor full screen. Opening a photo zooms the editor in
//! as a card like desktop; going back shrinks it into the minimized bar at the
//! bottom of the library, and tapping the bar grows it out again. Each screen
//! keeps its own content clear of the system insets.

use std::sync::Arc;

use futures::channel::mpsc::UnboundedReceiver;
use futures::StreamExt as _;
use gpui::{
    div, prelude::*, px, size, AnyElement, App, Bounds, Context, Entity, FocusHandle,
    KeyDownEvent, Pixels, Size, Subscription, Task, Window, WindowAppearance,
    WindowBounds, WindowOptions,
};
use gpui_component::Root;
use shade_gpui::core::{Core, HostMessage};
use shade_gpui::store::{Store, View};
use shade_gpui::theme::{self, Style};
use shade_gpui::transition::{
    ease_in_out_cubic, stacked_views, TransitionFrame, ViewTransitions, LIBRARY_DIM,
};

use crate::editor::EditorScreen;
use crate::library::{
    minimized_bounds, minimized_photo, LibraryScreen, MINIMIZED_HEIGHT, MINIMIZED_RADIUS,
    MINIMIZED_THUMB,
};

/// Window size when the touch UI runs on a desktop during development.
pub const DEVELOPMENT_WINDOW: (f32, f32) = (393., 852.);

pub struct MobileApp {
    pub store: Entity<Store>,
    pub library: Entity<LibraryScreen>,
    pub editor: Entity<EditorScreen>,
    pub transitions: ViewTransitions,
    /// Focused so key events (Android's Back arrives as escape) reach the app.
    pub focus: FocusHandle,
    pub _pump: Task<()>,
    /// Platform glue living as long as the window (pinches on iOS).
    pub _platform_tasks: Vec<Task<()>>,
    pub _subscriptions: Vec<Subscription>,
}

impl MobileApp {
    pub fn new(
        core: Arc<Core>,
        mut messages: UnboundedReceiver<HostMessage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = cx.new(|cx| Store::new(core, cx));
        let library = cx.new(|cx| LibraryScreen::new(store.clone(), window, cx));
        let editor = cx.new(|_| EditorScreen::new(store.clone()));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Messages are applied strictly in arrival order on the foreground.
        let pump = cx.spawn_in(window, async move |this, cx| {
            while let Some(message) = messages.next().await {
                let delivered = this.update_in(cx, |this, window, cx| {
                    let mut ask = |message: &str, answers: &[&str], cx: &mut App| {
                        crate::alert::ask(window, message, answers, cx)
                    };
                    shade_gpui::store::deliver(&this.store, message, &mut ask, cx)
                });
                if delivered.is_err() {
                    break;
                }
            }
        });
        #[allow(unused_mut)]
        let mut subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            // Pointer-rate viewport changes only redraw the canvas.
            cx.subscribe(&store, |_, _, _: &shade_gpui::store::ViewportChanged, cx| {
                cx.notify()
            }),
            // The drawer moving or settling freezes or unfreezes the preview.
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.observe_in(&store, window, |_, store, window, cx| {
                shade_gpui::toasts::flush(&store, window, cx)
            }),
        ];
        #[cfg(target_os = "android")]
        subscriptions.push(crate::android::watch_photos_access(&store, window, cx));
        #[cfg(target_os = "android")]
        subscriptions.extend(crate::android::keep_serving_peers(&store, window, cx));
        #[allow(unused_mut)]
        let mut platform_tasks = Vec::new();
        #[cfg(target_os = "ios")]
        platform_tasks.push(crate::ios::forward_pinches(window, cx));
        Self {
            store,
            library,
            editor,
            transitions: ViewTransitions::new(),
            focus,
            _pump: pump,
            _platform_tasks: platform_tasks,
            _subscriptions: subscriptions,
        }
    }

    /// System Back (escape): close an open sheet or menu, else leave the editor, else
    /// send the app to the background like any Android root screen.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        let library = self.library.read(cx);
        if self.store.read(cx).media.device_dialog {
            self.store.update(cx, |s, cx| s.close_device_dialog(cx));
        } else if self.store.read(cx).media.s3_draft.is_some() {
            self.store.update(cx, |s, cx| s.close_s3_form(cx));
        } else if library.menu.is_some() && library.menu_closing.is_none() {
            self.library
                .update(cx, |library, cx| library.set_menu(None, cx));
        } else if self.store.read(cx).view == View::Editor {
            self.store.update(cx, |s, cx| s.show_library(cx));
        } else {
            cx.hide();
        }
    }

    pub fn open_window(
        core: Arc<Core>,
        messages: UnboundedReceiver<HostMessage>,
        cx: &mut App,
    ) {
        let options = match cfg!(any(target_os = "ios", target_os = "android")) {
            true => WindowOptions::default(),
            false => {
                let (width, height) = DEVELOPMENT_WINDOW;
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(width), px(height)),
                        cx,
                    ))),
                    ..Default::default()
                }
            }
        };
        cx.open_window(options, |window, cx| {
            // Always dark: photos read best on black, whatever the system appearance.
            theme::apply(WindowAppearance::Dark, Some(window), cx);
            let view = cx.new(|cx| MobileApp::new(core, messages, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("failed to open main window");
    }
}

impl Render for MobileApp {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Evict replaced images (old previews, thumbnails) from the sprite
        // atlas before drawing the new frame, or GPU memory grows with every
        // preview until the system kills the app.
        let drops = self
            .store
            .update(cx, |s, _| std::mem::take(&mut s.pending_drops));
        for old in drops {
            window
                .drop_image(old)
                .expect("failed to drop image from atlas");
        }
        let style = *cx.global::<Style>();
        let view = self.store.read(cx).view;
        let progress = self.transitions.progress(view);
        // The card, or the stage above a moving drawer, resizes every frame:
        // keep showing the editor's preview, scaled, until it settles.
        let frozen = progress.is_some() || self.editor.read(cx).drawer_moving();
        self.store.update(cx, |s, _| s.set_viewport_frozen(frozen));
        let restoring = self.library.read(cx).restoring;
        match progress {
            Some(_) => window.request_animation_frame(),
            None if restoring => self.library.update(cx, |l, _| l.restoring = false),
            None => {}
        }
        // 0 = the full editor, 1 = minimized into the bar.
        let minimized = match progress {
            Some((View::Editor, t)) => Some(t),
            Some((View::Library, t)) if restoring => Some(1. - t),
            _ => None,
        };
        let body = match minimized {
            Some(p) => {
                let screen = window.viewport_size();
                let bar = minimized_bounds(screen, window.insets().effective());
                minimizing(
                    self.library.clone().into_any_element(),
                    self.editor.clone().into_any_element(),
                    self.store.read(cx),
                    p,
                    screen,
                    bar,
                    &style,
                )
                .into_any_element()
            }
            None => {
                let frame = match progress {
                    Some((_, t)) => TransitionFrame::opening(t),
                    None => TransitionFrame::resting(view),
                };
                let library = frame
                    .library_y
                    .map(|_| self.library.clone().into_any_element());
                let editor = frame.editor.map(|_| self.editor.clone().into_any_element());
                stacked_views(library, editor, frame, gpui::black()).into_any_element()
            }
        };
        div()
            .id("shade")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.back(cx);
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .bg(style.surface)
            .text_color(style.text)
            .text_size(theme::FONT_SIZE)
            .child(body)
    }
}

/// The editor at `p` of the way (0..=1) into the minimized bar at `bar`: the
/// live editor fades out early while a card with its photo shrinks from the
/// full `screen` into the bar; the library undims and the card hands over to
/// the bar at the end. Played backwards to restore.
pub fn minimizing(
    library: AnyElement,
    editor: AnyElement,
    state: &Store,
    p: f32,
    screen: Size<Pixels>,
    bar: Bounds<Pixels>,
    style: &Style,
) -> impl IntoElement {
    let e = ease_in_out_cubic(p);
    let lerp = |from: Pixels, to: Pixels| from + (to - from) * e;
    let photo_inset = px((MINIMIZED_HEIGHT - MINIMIZED_THUMB) / 2.);
    let card = div()
        .absolute()
        .left(lerp(px(0.), bar.left()))
        .top(lerp(px(0.), bar.top()))
        .w(lerp(screen.width, bar.size.width))
        .h(lerp(screen.height, bar.size.height))
        .rounded(lerp(px(0.), px(MINIMIZED_RADIUS)))
        .overflow_hidden()
        .bg(gpui::black())
        .opacity(1. - ((p - 0.85) / 0.15).clamp(0., 1.))
        .child(div().absolute().inset_0().bg(style.panel).opacity(e))
        .child(
            minimized_photo(state)
                .absolute()
                .left(lerp(px(0.), photo_inset))
                .top(lerp(px(0.), photo_inset))
                .w(lerp(screen.width, px(MINIMIZED_THUMB)))
                .h(lerp(screen.height, px(MINIMIZED_THUMB))),
        );
    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .child(div().absolute().size_full().child(library))
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(gpui::black().opacity(LIBRARY_DIM * (1. - e))),
        )
        .child(card)
        .child(
            div()
                .absolute()
                .size_full()
                .opacity(1. - (p / 0.3).min(1.))
                .child(editor),
        )
}
