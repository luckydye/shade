//! Active snap guides (`drawSnapGuides`): dashed lines across the viewport
//! for every guide in `Store::canvas.snap_guides`. Any gesture that snaps
//! (image move here, text move in the text overlay) fills that list.

use gpui::{App, Window};
use crate::canvas_math::snap::{
    snap_guide_screen_segment, DEFAULT_SNAP_GUIDE_COLOR, DEFAULT_SNAP_GUIDE_DASH,
    DEFAULT_SNAP_GUIDE_LINE_WIDTH,
};

use super::{rgba, stroke, Overlay, OverlayView};
use crate::store::Store;

pub struct SnapGuideOverlay;

impl Overlay for SnapGuideOverlay {
    fn paint(&self, store: &Store, view: &OverlayView, window: &mut Window, _: &App) {
        for guide in &store.canvas.snap_guides {
            let segment = snap_guide_screen_segment(guide, view.transform, view.screen);
            stroke(
                view,
                &segment,
                false,
                DEFAULT_SNAP_GUIDE_LINE_WIDTH as f32,
                Some(DEFAULT_SNAP_GUIDE_DASH[0] as f32),
                rgba(DEFAULT_SNAP_GUIDE_COLOR),
                window,
            );
        }
    }
}
