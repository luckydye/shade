//! Red coverage tint of the selected layer's mask, whatever its kind. Input
//! (painting, gradient handles, subject picks) stays in the owning overlays.

use gpui::{App, Window};
use crate::canvas_math::types::Rect;

use super::{Overlay, OverlayView};
use crate::store::Store;

pub struct MaskOverlayPainter;

impl Overlay for MaskOverlayPainter {
    fn paint(&self, store: &Store, view: &OverlayView, window: &mut Window, _: &App) {
        if !store.mask_overlay_active() {
            return;
        }
        let Some(overlay) = &store.layer_tools.mask_overlay else {
            return;
        };
        let (w, h) = store.canvas_size();
        let bounds = view.window_bounds(view.rect_to_screen(Rect {
            x: 0.0,
            y: 0.0,
            width: f64::from(w),
            height: f64::from(h),
        }));
        window
            .paint_image(bounds, bounds, (0.).into(), overlay.image.clone(), 0, false)
            .expect("failed to paint the mask overlay");
    }
}
