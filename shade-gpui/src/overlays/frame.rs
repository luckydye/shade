//! Crop tool: the selected artboard's output frame with eight resize handles
//! (`drawFrameOverlay` / `frameHandleAtPoint` in `Viewport.tsx`). The area
//! outside the frame is dimmed; the drag edits a draft that is committed on
//! release.

use gpui::{App, Context, CursorStyle, Window};
use shade_canvas::crop::{drag_frame_handle, FrameResizeHandle};
use shade_canvas::types::{Point, Rect};

use super::{handle, Overlay, OverlayView, Pointer};
use crate::canvas::{FrameDrag, Tool};
use crate::store::Store;

/// Screen-pixel hit slop around a frame handle.
pub const HANDLE_SLOP: f64 = 8.0;
pub const HANDLE_SIZE: f64 = 6.0;

pub struct FrameOverlay;

pub fn handle_at(store: &Store, view: &OverlayView, position: Point) -> Option<FrameResizeHandle> {
    if store.canvas.tool != Tool::Crop {
        return None;
    }
    let frame = store.draft_frame()?;
    FrameResizeHandle::ALL.into_iter().find(|handle| {
        let p = view.to_screen(handle.point(frame));
        (position.x - p.x).abs() <= HANDLE_SLOP && (position.y - p.y).abs() <= HANDLE_SLOP
    })
}

impl Overlay for FrameOverlay {
    fn pointer_down(&self, store: &mut Store, view: &OverlayView, pointer: &Pointer, _: &mut Context<Store>) -> bool {
        let Some(handle) = handle_at(store, view, pointer.position) else {
            return false;
        };
        let frame = store.committed_frame().expect("a handle implies a frame");
        store.canvas.frame_drag = Some(FrameDrag {
            handle,
            start: pointer.position,
            start_frame: frame,
            frame,
        });
        true
    }

    fn pointer_move(&self, store: &mut Store, view: &OverlayView, pointer: &Pointer, _: &mut Context<Store>) {
        let ratio = store.crop_aspect_ratio();
        let drag = store.canvas.frame_drag.as_mut().expect("frame gesture without a drag");
        let scale = view.transform.scale;
        drag.frame = drag_frame_handle(
            drag.start_frame,
            drag.handle,
            (pointer.position.x - drag.start.x) / scale,
            (pointer.position.y - drag.start.y) / scale,
            ratio,
        );
    }

    fn pointer_up(&self, store: &mut Store, _: &OverlayView, _: &Pointer, cx: &mut Context<Store>) {
        let drag = store.canvas.frame_drag.take().expect("frame gesture without a drag");
        store.set_frame(drag.frame, cx);
    }

    fn cursor(&self, store: &Store, view: &OverlayView, position: Point) -> Option<CursorStyle> {
        Some(match handle_at(store, view, position)? {
            FrameResizeHandle::TopLeft | FrameResizeHandle::BottomRight => {
                CursorStyle::ResizeUpLeftDownRight
            }
            FrameResizeHandle::TopRight | FrameResizeHandle::BottomLeft => {
                CursorStyle::ResizeUpRightDownLeft
            }
            FrameResizeHandle::Top | FrameResizeHandle::Bottom => CursorStyle::ResizeUpDown,
            FrameResizeHandle::Left | FrameResizeHandle::Right => CursorStyle::ResizeLeftRight,
        })
    }

    fn paint(&self, store: &Store, view: &OverlayView, window: &mut Window, _: &App) {
        if store.canvas.tool != Tool::Crop {
            return;
        }
        let Some(frame) = store.draft_frame() else {
            return;
        };
        let rect = view.rect_to_screen(frame);
        let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
        let (w, h) = (view.screen.width, view.screen.height);
        let dim = gpui::hsla(0., 0., 0., 0.55);
        // Four bands around the frame.
        for band in [
            Rect { x: 0.0, y: 0.0, width: w, height: rect.y.max(0.0) },
            Rect { x: 0.0, y: bottom, width: w, height: (h - bottom).max(0.0) },
            Rect { x: 0.0, y: rect.y, width: rect.x.max(0.0), height: rect.height },
            Rect { x: right, y: rect.y, width: (w - right).max(0.0), height: rect.height },
        ] {
            window.paint_quad(gpui::fill(view.window_bounds(band), dim));
        }
        window.paint_quad(gpui::outline(
            view.window_bounds(rect),
            gpui::hsla(0., 0., 1., 0.95),
            gpui::BorderStyle::Solid,
        ));
        for handle_kind in FrameResizeHandle::ALL {
            handle(view, view.to_screen(handle_kind.point(frame)), HANDLE_SIZE, gpui::white(), window);
        }
    }
}
