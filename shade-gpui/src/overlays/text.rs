//! Text layers on the canvas (shade-web Viewport.tsx text tool): the text
//! tool adds a layer at the click or edits the one under it. With the select
//! tool a press on a text layer selects it and drags it, a double click edits
//! it, a press elsewhere ends editing. The selected text layer is outlined.
//! The text field and the quick controls live in `views/layer_controls.rs`
//! (they own input state).

use gpui::{App, Context, CursorStyle, Window};
use crate::canvas_math::types::{Point, Rect};

use super::{stroke, Overlay, OverlayView, Pointer};
use crate::canvas::{distance, Tool, DRAG_THRESHOLD};
use crate::layer_tools::TextDrag;
use crate::store::Store;

pub const OUTLINE: u32 = 0x60a5fa;

pub struct TextOverlay;

impl Overlay for TextOverlay {
    fn pointer_down(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) -> bool {
        let under = store.text_layer_at(view, pointer.position);
        if store.layer_tools.editing_text.is_some() && under != store.editing_text_index() {
            store.finish_text_editing(cx);
        }
        if store.canvas.tool == Tool::Text {
            store.text_tool_click(view, pointer.position, cx);
            return true;
        }
        if store.canvas.tool != Tool::Select || store.brush_active() {
            return false;
        }
        let Some(idx) = under else {
            return false;
        };
        if pointer.click_count >= 2 {
            let id = store.layer_id_at(idx);
            store.start_text_editing(id, cx);
            return true;
        }
        let t = &store.text_layer(idx).expect("hit a text layer").transform;
        let origin = (t.tx, t.ty);
        let id = store.layer_id_at(idx);
        store.select_layer(id, cx);
        let bounds = store
            .text_bounds(idx)
            .expect("hit a text layer with bounds");
        store.layer_tools.text_drag = Some(TextDrag {
            idx,
            start: pointer.position,
            origin,
            bounds,
            moved: false,
        });
        store.begin_live_edits();
        true
    }

    fn pointer_move(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) {
        let Some(drag) = store.layer_tools.text_drag.as_mut() else {
            return;
        };
        drag.moved |= distance(pointer.position, drag.start) >= DRAG_THRESHOLD;
        if !drag.moved {
            return;
        }
        let scale = view.scale();
        let (idx, (x, y)) = (drag.idx, drag.origin);
        let tx = x + ((pointer.position.x - drag.start.x) / scale) as f32;
        let ty = y + ((pointer.position.y - drag.start.y) / scale) as f32;
        store.set_text_position(idx, tx, ty, cx);
    }

    fn pointer_up(
        &self,
        store: &mut Store,
        _: &OverlayView,
        _: &Pointer,
        cx: &mut Context<Store>,
    ) {
        if store.layer_tools.text_drag.take().is_some() {
            store.end_live_edits();
            cx.notify();
        }
    }

    fn cursor(
        &self,
        store: &Store,
        view: &OverlayView,
        position: Point,
    ) -> Option<CursorStyle> {
        match store.canvas.tool {
            Tool::Text => Some(CursorStyle::IBeam),
            Tool::Select if store.text_layer_at(view, position).is_some() => {
                Some(CursorStyle::OpenHand)
            }
            _ => None,
        }
    }

    /// Outline the selected text layer while it is not being edited (the
    /// field draws its own border).
    fn paint(&self, store: &Store, view: &OverlayView, window: &mut Window, _: &App) {
        let Some((idx, text)) = store.selected_text_layer() else {
            return;
        };
        if store.editing_text_index() == Some(idx) {
            return;
        }
        // During a drag, re-rendered bounds arrive late; place the bounds from
        // the press by the move so far instead.
        let rect = match store
            .layer_tools
            .text_drag
            .as_ref()
            .filter(|d| d.idx == idx)
        {
            Some(drag) => Rect {
                x: drag.bounds.x + f64::from(text.transform.tx - drag.origin.0),
                y: drag.bounds.y + f64::from(text.transform.ty - drag.origin.1),
                ..drag.bounds
            },
            None => match store.text_bounds(idx) {
                Some(rect) => rect,
                None => return,
            },
        };
        let r = view.rect_to_screen(rect);
        let corners = [
            Point { x: r.x, y: r.y },
            Point {
                x: r.x + r.width,
                y: r.y,
            },
            Point {
                x: r.x + r.width,
                y: r.y + r.height,
            },
            Point {
                x: r.x,
                y: r.y + r.height,
            },
        ];
        stroke(
            view,
            &corners,
            true,
            1.,
            None,
            crate::theme::c(OUTLINE),
            window,
        );
    }
}
