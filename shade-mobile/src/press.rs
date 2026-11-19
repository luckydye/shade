//! Press feedback for touch. GPUI turns a tap into a mouse press and release
//! at the moment the finger lifts, so `.active()` styles never get painted
//! for a finger. A [`press_highlight`] child instead lights up its parent
//! from the moment a finger lands on it until the finger lifts or starts a
//! pan. It does not claim the touch: taps still click and pans still scroll.

use gpui::{
    canvas, prelude::*, px, App, DispatchPhase, ElementId, Global, HitboxBehavior, Hsla,
    MouseUpEvent, Pixels, ScrollEvent, TouchDragEvent, TouchPhase, Window,
};

/// The element a finger rests on.
#[derive(Default)]
pub struct Pressed(pub Option<ElementId>);

impl Global for Pressed {}

/// Highlight painted over a pressed element.
pub fn press_color() -> Hsla {
    gpui::white().opacity(0.15)
}

/// A layer covering its parent (whose corners are rounded by `radius`; a
/// large radius rounds them fully) that lights the parent up while a finger
/// rests on it. Add it as the parent's last child.
pub fn press_highlight(id: impl Into<ElementId>, radius: Pixels) -> impl IntoElement {
    let id = id.into();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            if is_pressed(&id, cx) {
                let radius = radius.min(bounds.size.width.min(bounds.size.height) / 2.);
                window.paint_quad(gpui::fill(bounds, press_color()).corner_radii(radius));
            }
            let own = id.clone();
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || event.phase != TouchPhase::Started {
                    return;
                }
                match hitbox.is_hovered(window) {
                    true => set_pressed(Some(own.clone()), window, cx),
                    false => release(&own, window, cx),
                }
            });
            let own = id.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    release(&own, window, cx);
                }
            });
            let own = id.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.touch_phase == TouchPhase::Started
                {
                    release(&own, window, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A press highlight for a fully rounded parent.
pub fn round_press_highlight(id: impl Into<ElementId>) -> impl IntoElement {
    press_highlight(id, px(f32::MAX))
}

pub fn is_pressed(id: &ElementId, cx: &App) -> bool {
    cx.try_global::<Pressed>()
        .is_some_and(|pressed| pressed.0.as_ref() == Some(id))
}

pub fn set_pressed(id: Option<ElementId>, window: &mut Window, cx: &mut App) {
    cx.set_global(Pressed(id));
    window.refresh();
}

/// Clear the pressed element if it is `id`.
pub fn release(id: &ElementId, window: &mut Window, cx: &mut App) {
    if is_pressed(id, cx) {
        set_pressed(None, window, cx);
    }
}
