//! Library ↔ editor switch, shared by the apps: the editor is a card stacked
//! on the library that zooms in from an inset (and back out), while the
//! library first nudges up (anticipation), then recedes and dims. The editor
//! keeps showing its last preview scaled while the card resizes (see
//! `Store::viewport_frozen`).

use std::time::{Duration, Instant};

use gpui::{div, ease_out_quint, prelude::*, px, AnyElement, Div, Hsla};

use crate::store::View;

pub const OPEN_DURATION: Duration = Duration::from_millis(340);
pub const CLOSE_DURATION: Duration = Duration::from_millis(260);
/// Share of the open spent on the library's anticipation before the card moves.
pub const ANTICIPATION: f32 = 0.16;
pub const ANTICIPATION_RISE: f32 = 4.;
pub const LIBRARY_SINK: f32 = 10.;
pub const CARD_INSET: f32 = 48.;
pub const CARD_RADIUS: f32 = 16.;
pub const LIBRARY_DIM: f32 = 0.5;

/// One frame of a switch (or the resting state).
#[derive(Clone, Copy, PartialEq)]
pub struct TransitionFrame {
    /// Vertical offset of the library, or `None` when it is hidden.
    pub library_y: Option<f32>,
    pub editor: Option<Card>,
    pub dim: f32,
    /// The library sidebar morphing into the editor's photo strip (desktop).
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

/// The view shown by the last render and the switch away from the one
/// before it, if it is still running.
pub struct ViewTransitions {
    pub shown_view: View,
    pub transition: Option<ViewTransition>,
}

impl ViewTransitions {
    pub fn new() -> Self {
        Self {
            shown_view: View::Library,
            transition: None,
        }
    }

    /// The running switch for `view` as the view it leaves and its progress
    /// (0..1), or `None` at rest. A change of view starts one.
    pub fn progress(&mut self, view: View) -> Option<(View, f32)> {
        if view != self.shown_view {
            self.transition = Some(ViewTransition {
                from: self.shown_view,
                started: Instant::now(),
            });
            self.shown_view = view;
        }
        let transition = self.transition.as_ref()?;
        let duration = match transition.from {
            View::Library => OPEN_DURATION,
            View::Editor => CLOSE_DURATION,
        };
        let t = transition.started.elapsed().as_secs_f32() / duration.as_secs_f32();
        if t >= 1. {
            self.transition = None;
            return None;
        }
        Some((transition.from, t))
    }

    /// The frame to draw for `view` now, and whether a switch is running
    /// (the caller then requests another frame).
    pub fn frame(&mut self, view: View) -> (TransitionFrame, bool) {
        match self.progress(view) {
            None => (TransitionFrame::resting(view), false),
            Some((View::Library, t)) => (TransitionFrame::opening(t), true),
            Some((View::Editor, t)) => (TransitionFrame::closing(t), true),
        }
    }
}

/// The library (offset by `frame.library_y`) with the editor card on top,
/// inset and faded as `frame` says, on `card_background`; the library dims
/// under the card.
pub fn stacked_views(
    library: Option<AnyElement>,
    editor: Option<AnyElement>,
    frame: TransitionFrame,
    card_background: Hsla,
) -> Div {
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
                .bg(card_background)
                .opacity(card.opacity)
                .when(card.inset > 0., |card| card.shadow_lg())
                .child(editor)
        }))
}
