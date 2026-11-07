//! Text layers on the canvas (shade-web Viewport.tsx text tool): the text
//! tool adds a layer at the click or edits the one under it, a double click
//! edits a text layer, a press elsewhere ends editing. The text field and the
//! quick controls live in `views/layer_controls.rs` (they own input state).

use gpui::{Context, CursorStyle};
use shade_canvas::types::Point;

use super::{Overlay, OverlayView, Pointer};
use crate::canvas::Tool;
use crate::store::Store;

pub struct TextOverlay;

impl Overlay for TextOverlay {
    fn pointer_down(&self, store: &mut Store, view: &OverlayView, pointer: &Pointer, cx: &mut Context<Store>) -> bool {
        let under = store.text_layer_at(view, pointer.position);
        if store.layer_tools.editing_text.is_some_and(|editing| under != Some(editing)) {
            store.finish_text_editing(cx);
        }
        if store.canvas.tool == Tool::Text {
            store.text_tool_click(view, pointer.position, cx);
            return true;
        }
        let Some(idx) = under.filter(|_| pointer.click_count >= 2 && !store.brush_active()) else {
            return false;
        };
        store.start_text_editing(idx, cx);
        true
    }

    fn cursor(&self, store: &Store, _: &OverlayView, _: Point) -> Option<CursorStyle> {
        (store.canvas.tool == Tool::Text).then_some(CursorStyle::IBeam)
    }
}
