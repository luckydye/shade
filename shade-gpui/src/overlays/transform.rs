//! Image layer transform mode: move / scale / rotate the image layer while it
//! is selected (`drawImageLayerOverlay` and the `image_*` gestures in
//! `Viewport.tsx`). Moves snap to artboard and layer edges/centers (cmd
//! disables snapping); shift keeps the aspect while scaling and snaps rotation
//! to 5 degrees. The layer re-renders live during the drag and commits as one
//! edit on release.

use gpui::{App, Context, CursorStyle, Window};
use crate::canvas_math::layer_transform::{
    point_in_convex_quad, resize_from_corner, rotate_by, rotate_handle, CornerHandle,
    ImageTransform, HANDLE_HIT_RADIUS,
};
use crate::canvas_math::snap::{
    compute_snap_guides, snap_rect_to_guides, SnapGuideQuery, SnapTarget,
    DEFAULT_SNAP_RADIUS_PX,
};
use crate::canvas_math::types::Point;

use super::{handle, stroke, Overlay, OverlayView, Pointer};
use crate::canvas::{distance, ImageDrag, ImageDragKind, Tool};
use crate::store::Store;

/// Screen-pixel distance within which a moving layer snaps to a guide.
pub const SNAP_THRESHOLD_PX: f64 = 8.0;
pub const ACCENT: u32 = 0x60a5fa;

pub struct ImageTransformOverlay;

/// Screen geometry of the edited layer: `(layer_idx, transform, corners, center)`.
pub fn layer_box(
    store: &Store,
    view: &OverlayView,
) -> Option<(usize, ImageTransform, [Point; 4], Point)> {
    if store.canvas.tool != Tool::Select || store.selected_image_layer().is_none() {
        return None;
    }
    let (idx, committed) = store.transform_target()?;
    let (width, height) = store.image_layer_size(idx)?;
    let transform = match &store.canvas.image_drag {
        Some(drag) if drag.layer_idx == idx => drag.transform,
        _ => committed,
    };
    let corners = transform.quad(width, height).map(|p| view.to_screen(p));
    let center = view.to_screen(transform.center(width, height));
    Some((idx, transform, corners, center))
}

pub fn hit(
    store: &Store,
    view: &OverlayView,
    position: Point,
) -> Option<(usize, ImageTransform, ImageDragKind)> {
    let (idx, transform, corners, center) = layer_box(store, view)?;
    if let Some(corner) = CornerHandle::ALL
        .into_iter()
        .find(|c| distance(corners[c.index()], position) <= HANDLE_HIT_RADIUS)
    {
        return Some((idx, transform, ImageDragKind::Resize(corner)));
    }
    let (_, rotate) = rotate_handle(&corners, center);
    if distance(rotate, position) <= HANDLE_HIT_RADIUS {
        let start_angle = (position.y - center.y).atan2(position.x - center.x);
        return Some((
            idx,
            transform,
            ImageDragKind::Rotate {
                center,
                start_angle,
            },
        ));
    }
    point_in_convex_quad(position, &corners).then_some((
        idx,
        transform,
        ImageDragKind::Move { start: position },
    ))
}

impl Overlay for ImageTransformOverlay {
    fn pointer_down(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        _: &mut Context<Store>,
    ) -> bool {
        let Some((layer_idx, origin, kind)) = hit(store, view, pointer.position) else {
            return false;
        };
        store.canvas.image_drag = Some(ImageDrag {
            layer_idx,
            kind,
            origin,
            transform: origin,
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
        let drag = store
            .canvas
            .image_drag
            .as_ref()
            .expect("transform gesture without a drag");
        let (layer_idx, origin) = (drag.layer_idx, drag.origin);
        let (width, height) = store
            .image_layer_size(layer_idx)
            .expect("transform gesture without an artboard");
        let modifiers = pointer.modifiers;
        let transform = match drag.kind {
            ImageDragKind::Move { start } => {
                let moved = ImageTransform {
                    tx: origin.tx + (pointer.position.x - start.x) / view.scale(),
                    ty: origin.ty + (pointer.position.y - start.y) / view.scale(),
                    ..origin
                };
                if modifiers.platform {
                    moved
                } else {
                    snap_move(store, view, layer_idx, moved)
                }
            }
            ImageDragKind::Resize(corner) => resize_from_corner(
                corner,
                origin,
                width,
                height,
                view.to_artboard(pointer.position),
                modifiers.shift,
            ),
            ImageDragKind::Rotate {
                center,
                start_angle,
            } => {
                let angle =
                    (pointer.position.y - center.y).atan2(pointer.position.x - center.x);
                rotate_by(origin, start_angle, angle, modifiers.shift)
            }
        };
        store
            .canvas
            .image_drag
            .as_mut()
            .expect("transform gesture without a drag")
            .transform = transform;
        store.defer_final_preview(cx);
        store.set_image_transform(layer_idx, transform, cx);
    }

    fn pointer_up(
        &self,
        store: &mut Store,
        _: &OverlayView,
        _: &Pointer,
        _: &mut Context<Store>,
    ) {
        store
            .canvas
            .image_drag
            .take()
            .expect("transform gesture without a drag");
        store.end_live_edits();
    }

    fn cursor(
        &self,
        store: &Store,
        view: &OverlayView,
        position: Point,
    ) -> Option<CursorStyle> {
        Some(match hit(store, view, position)?.2 {
            ImageDragKind::Resize(CornerHandle::TopLeft | CornerHandle::BottomRight) => {
                CursorStyle::ResizeUpLeftDownRight
            }
            ImageDragKind::Resize(_) => CursorStyle::ResizeUpRightDownLeft,
            ImageDragKind::Rotate { .. } => CursorStyle::PointingHand,
            ImageDragKind::Move { .. } => CursorStyle::OpenHand,
        })
    }

    fn paint(&self, store: &Store, view: &OverlayView, window: &mut Window, _: &App) {
        let Some((_, _, corners, center)) = layer_box(store, view) else {
            return;
        };
        let accent = gpui::rgb(ACCENT);
        stroke(
            view,
            &corners,
            true,
            1.5,
            None,
            gpui::rgba(0x60a5faf2).into(),
            window,
        );
        for corner in corners {
            handle(view, corner, 6.0, accent.into(), window);
        }
        let (anchor, rotate) = rotate_handle(&corners, center);
        stroke(
            view,
            &[anchor, rotate],
            false,
            1.0,
            None,
            gpui::rgba(0x60a5fa99).into(),
            window,
        );
        let mut circle = gpui::PathBuilder::fill();
        let r = 5.0;
        circle.move_to(view.window(Point {
            x: rotate.x + r,
            y: rotate.y,
        }));
        circle.arc_to(
            gpui::point(gpui::px(r as f32), gpui::px(r as f32)),
            gpui::px(0.),
            false,
            true,
            view.window(Point {
                x: rotate.x - r,
                y: rotate.y,
            }),
        );
        circle.arc_to(
            gpui::point(gpui::px(r as f32), gpui::px(r as f32)),
            gpui::px(0.),
            false,
            true,
            view.window(Point {
                x: rotate.x + r,
                y: rotate.y,
            }),
        );
        window.paint_path(circle.build().expect("circle path is valid"), accent);
    }
}

/// Snap a moved layer's bounds to artboard and other layers' edges / centers;
/// records the active guides for `SnapGuideOverlay`.
pub fn snap_move(
    store: &mut Store,
    view: &OverlayView,
    layer_idx: usize,
    moved: ImageTransform,
) -> ImageTransform {
    let artboard = store
        .selected_artboard()
        .expect("snapping without an artboard");
    let scale = artboard.scale();
    let size = |idx: usize| {
        store
            .image_layer_size(idx)
            .expect("snapping without an artboard")
    };
    let (width, height) = size(layer_idx);
    let to_world = |rect: crate::canvas_math::types::Rect| artboard.to_world(rect);
    let stack = store
        .stack
        .as_ref()
        .expect("snapping without a layer stack");
    let targets: Vec<SnapTarget> = stack
        .layers
        .iter()
        .enumerate()
        .filter(|(idx, layer)| {
            *idx != layer_idx && layer.visible && layer.kind == shade_app::editor::LayerKind::Image
        })
        .map(|(idx, layer)| {
            let t = layer
                .transform
                .as_ref()
                .map_or(ImageTransform::IDENTITY, |t| ImageTransform {
                    tx: f64::from(t.tx),
                    ty: f64::from(t.ty),
                    scale_x: f64::from(t.scale_x),
                    scale_y: f64::from(t.scale_y),
                    rotation: f64::from(t.rotation),
                });
            let (width, height) = size(idx);
            SnapTarget {
                id: format!("layer:{idx}"),
                bounds: to_world(t.bounds(width, height)),
                edges: true,
                center: true,
            }
        })
        .collect();
    let artboards: Vec<_> = store.canvas.artboards.iter().map(|a| a.shape()).collect();
    let guides = compute_snap_guides(&SnapGuideQuery {
        camera: store.viewport.camera,
        screen: store.viewport.screen,
        fit: store.fit().expect("snapping without a fit"),
        artboards: &artboards,
        targets: &targets,
        radius_px: DEFAULT_SNAP_RADIUS_PX,
    });
    let snapped = snap_rect_to_guides(
        &guides,
        to_world(moved.bounds(width, height)),
        SNAP_THRESHOLD_PX / view.transform.scale,
    );
    store.canvas.snap_guides = snapped.guides;
    // Guides and deltas are world units; the transform is artboard-local.
    ImageTransform {
        tx: moved.tx + snapped.dx / scale,
        ty: moved.ty + snapped.dy / scale,
        ..moved
    }
}
