//! Subject picking: click an object to mask it, Alt-click to remove the
//! area under the pointer. The mask itself lives on the layer (the core
//! replaces it on every pick); the shared mask overlay paints the tint.

use gpui::{Context, CursorStyle, MouseButton};
use crate::canvas_math::types::Point;

use super::{Overlay, OverlayView, Pointer};
use crate::store::Store;

pub struct SubjectOverlay;

impl Overlay for SubjectOverlay {
    fn pointer_down(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) -> bool {
        if !store.subject_active() || pointer.button != MouseButton::Left {
            return false;
        }
        // A double click is still one pick.
        if pointer.click_count > 1 {
            return true;
        }
        let positive = !pointer.modifiers.alt;
        store.add_subject_point(view, pointer.position, positive, cx);
        true
    }

    fn cursor(&self, store: &Store, _: &OverlayView, _: Point) -> Option<CursorStyle> {
        store.subject_active().then_some(CursorStyle::Crosshair)
    }
}
