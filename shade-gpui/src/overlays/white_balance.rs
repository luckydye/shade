//! Inspector white balance eyedropper: while armed, a viewport click picks
//! the neutral color under the pointer (see `Store::pick_white_balance`).

use gpui::{Context, CursorStyle};
use crate::canvas_math::types::Point;

use super::{Overlay, OverlayView, Pointer};
use crate::store::Store;

pub struct WhiteBalancePickerOverlay;

impl Overlay for WhiteBalancePickerOverlay {
    fn pointer_down(
        &self,
        store: &mut Store,
        _: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) -> bool {
        if store.white_balance_picker.is_none() {
            return false;
        }
        store.pick_white_balance(pointer.position, cx);
        true
    }

    fn cursor(&self, store: &Store, _: &OverlayView, _: Point) -> Option<CursorStyle> {
        store.white_balance_picker.map(|_| CursorStyle::Crosshair)
    }
}
