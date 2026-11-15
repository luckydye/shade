//! Crop tool: the selected artboard's output frame with eight resize handles
//! (`drawFrameOverlay` / `frameHandleAtPoint` in `Viewport.tsx`). The area
//! outside the frame is dimmed; the drag edits a draft that is committed on
//! release. Dragging in the band just outside the frame turns the image
//! about the frame center (shift snaps to 5°), showing a thirds grid.

use gpui::{App, Context, CursorStyle, Window};
use shade_canvas::crop::{drag_frame_handle, FrameResizeHandle};
use shade_canvas::layer_transform::ROTATION_SNAP_STEP;
use shade_canvas::types::{Point, Rect};

use super::{handle, Overlay, OverlayView, Pointer};
use crate::canvas::{contains, rect_center, FrameDrag, ImageDrag, ImageDragKind, Tool};
use crate::store::Store;

/// Screen-pixel hit slop around a frame handle.
pub const HANDLE_SLOP: f64 = 8.0;
pub const HANDLE_SIZE: f64 = 6.0;
/// Width (screen pixels) of the band outside the frame that rotates.
pub const ROTATE_BAND: f64 = 40.0;

/// Whether `position` lies in the rotate band around the frame.
pub fn in_rotate_band(store: &Store, view: &OverlayView, position: Point) -> bool {
    if store.canvas.tool != Tool::Crop || store.transform_target().is_none() {
        return false;
    }
    let Some(frame) = store.committed_frame() else {
        return false;
    };
    let rect = view.rect_to_screen(frame);
    let band = Rect {
        x: rect.x - ROTATE_BAND,
        y: rect.y - ROTATE_BAND,
        width: rect.width + 2.0 * ROTATE_BAND,
        height: rect.height + 2.0 * ROTATE_BAND,
    };
    contains(band, position) && !contains(rect, position)
}

pub struct FrameOverlay;

pub fn handle_at(
    store: &Store,
    view: &OverlayView,
    position: Point,
) -> Option<FrameResizeHandle> {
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
    fn pointer_down(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        _: &mut Context<Store>,
    ) -> bool {
        let Some(handle) = handle_at(store, view, pointer.position) else {
            if !in_rotate_band(store, view, pointer.position) {
                return false;
            }
            let (layer_idx, origin) = store
                .transform_target()
                .expect("the rotate band implies a layer");
            let frame = store
                .committed_frame()
                .expect("the rotate band implies a frame");
            let center = view.to_screen(rect_center(frame));
            let start_angle =
                (pointer.position.y - center.y).atan2(pointer.position.x - center.x);
            store.canvas.image_drag = Some(ImageDrag {
                layer_idx,
                kind: ImageDragKind::Rotate {
                    center,
                    start_angle,
                },
                origin,
                transform: origin,
            });
            store.begin_live_edits();
            return true;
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

    fn pointer_move(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) {
        if let Some(drag) = &store.canvas.image_drag {
            let ImageDragKind::Rotate {
                center,
                start_angle,
            } = drag.kind
            else {
                unreachable!("the crop tool only rotates");
            };
            let (layer_idx, origin) = (drag.layer_idx, drag.origin);
            let angle = (pointer.position.y - center.y)
                .atan2(pointer.position.x - center.x)
                - start_angle;
            let angle = match pointer.modifiers.shift {
                true => {
                    ((origin.rotation + angle) / ROTATION_SNAP_STEP).round()
                        * ROTATION_SNAP_STEP
                        - origin.rotation
                }
                false => angle,
            };
            let transform = store.turn_about_frame(origin, angle);
            store
                .canvas
                .image_drag
                .as_mut()
                .expect("checked above")
                .transform = transform;
            store.defer_final_preview(cx);
            store.set_image_transform(layer_idx, transform, cx);
            return;
        }
        let ratio = store.crop_aspect_ratio();
        let drag = store
            .canvas
            .frame_drag
            .as_mut()
            .expect("frame gesture without a drag");
        let scale = view.transform.scale;
        drag.frame = drag_frame_handle(
            drag.start_frame,
            drag.handle,
            (pointer.position.x - drag.start.x) / scale,
            (pointer.position.y - drag.start.y) / scale,
            ratio,
        );
    }

    fn pointer_up(
        &self,
        store: &mut Store,
        _: &OverlayView,
        _: &Pointer,
        cx: &mut Context<Store>,
    ) {
        if store.canvas.image_drag.take().is_some() {
            store.end_live_edits();
            return;
        }
        let drag = store
            .canvas
            .frame_drag
            .take()
            .expect("frame gesture without a drag");
        store.set_frame(drag.frame, cx);
    }

    fn cursor(
        &self,
        store: &Store,
        view: &OverlayView,
        position: Point,
    ) -> Option<CursorStyle> {
        if in_rotate_band(store, view, position)
            && handle_at(store, view, position).is_none()
        {
            return Some(CursorStyle::PointingHand);
        }
        Some(match handle_at(store, view, position)? {
            FrameResizeHandle::TopLeft | FrameResizeHandle::BottomRight => {
                CursorStyle::ResizeUpLeftDownRight
            }
            FrameResizeHandle::TopRight | FrameResizeHandle::BottomLeft => {
                CursorStyle::ResizeUpRightDownLeft
            }
            FrameResizeHandle::Top | FrameResizeHandle::Bottom => {
                CursorStyle::ResizeUpDown
            }
            FrameResizeHandle::Left | FrameResizeHandle::Right => {
                CursorStyle::ResizeLeftRight
            }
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
            Rect {
                x: 0.0,
                y: 0.0,
                width: w,
                height: rect.y.max(0.0),
            },
            Rect {
                x: 0.0,
                y: bottom,
                width: w,
                height: (h - bottom).max(0.0),
            },
            Rect {
                x: 0.0,
                y: rect.y,
                width: rect.x.max(0.0),
                height: rect.height,
            },
            Rect {
                x: right,
                y: rect.y,
                width: (w - right).max(0.0),
                height: rect.height,
            },
        ] {
            window.paint_quad(gpui::fill(view.window_bounds(band), dim));
        }
        if store.canvas.image_drag.is_some() {
            let line = gpui::hsla(0., 0., 1., 0.45);
            for i in 1..3 {
                let t = f64::from(i) / 3.0;
                let vertical = Rect {
                    x: rect.x + rect.width * t,
                    y: rect.y,
                    width: 1.0,
                    height: rect.height,
                };
                let horizontal = Rect {
                    x: rect.x,
                    y: rect.y + rect.height * t,
                    width: rect.width,
                    height: 1.0,
                };
                window.paint_quad(gpui::fill(view.window_bounds(vertical), line));
                window.paint_quad(gpui::fill(view.window_bounds(horizontal), line));
            }
        }
        window.paint_quad(gpui::outline(
            view.window_bounds(rect),
            gpui::hsla(0., 0., 1., 0.95),
            gpui::BorderStyle::Solid,
        ));
        for handle_kind in FrameResizeHandle::ALL {
            handle(
                view,
                view.to_screen(handle_kind.point(frame)),
                HANDLE_SIZE,
                gpui::white(),
                window,
            );
        }
    }
}
