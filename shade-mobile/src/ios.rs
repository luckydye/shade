//! Pinch to zoom on iOS: GPUI's iOS platform has no pinch recognition, so a
//! native `UIPinchGestureRecognizer` on GPUI's view sends its pinches into
//! the window as `PinchEvent`s. Once it recognizes a pinch, UIKit cancels the
//! view's touches, so the fingers do not also scroll or tap.

use std::cell::Cell;

use futures::channel::mpsc;
use futures::StreamExt as _;
use gpui::{px, Context, Modifiers, PinchEvent, PlatformInput, Task, TouchPhase, Window};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{
    define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_ui_kit::{UIGestureRecognizerState, UIPinchGestureRecognizer, UIView};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub struct PinchTargetIvars {
    sender: mpsc::UnboundedSender<PinchEvent>,
    /// The recognizer's scale at the last event (it reports the total).
    last_scale: Cell<f64>,
}

define_class!(
    /// Receives the recognizer's action and passes it on as a `PinchEvent`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PinchTargetIvars]
    pub struct PinchTarget;

    impl PinchTarget {
        #[unsafe(method(pinch:))]
        fn pinch(&self, recognizer: &UIPinchGestureRecognizer) {
            let state: UIGestureRecognizerState = unsafe { msg_send![recognizer, state] };
            let scale = recognizer.scale();
            let ivars = self.ivars();
            let (phase, delta) = match state {
                UIGestureRecognizerState::Began => (TouchPhase::Started, scale - 1.),
                UIGestureRecognizerState::Changed => {
                    (TouchPhase::Moved, scale / ivars.last_scale.get() - 1.)
                }
                UIGestureRecognizerState::Ended
                | UIGestureRecognizerState::Cancelled
                | UIGestureRecognizerState::Failed => (TouchPhase::Ended, 0.),
                _ => return,
            };
            ivars.last_scale.set(scale);
            let at = recognizer.locationInView(recognizer.view().as_deref());
            // The window is gone when nobody receives; nothing to zoom then.
            let _ = ivars.sender.unbounded_send(PinchEvent {
                position: gpui::point(px(at.x as f32), px(at.y as f32)),
                delta: delta as f32,
                modifiers: Modifiers::default(),
                phase,
            });
        }
    }
);

/// Recognize pinches on `window`'s view and dispatch them to it, for as long
/// as the returned task lives.
pub fn forward_pinches<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Task<()> {
    let mtm = MainThreadMarker::new().expect("windows are set up on the main thread");
    // The trait's handle, not GPUI's inherent `Window::window_handle`.
    let handle = HasWindowHandle::window_handle(window)
        .expect("an open window has a handle")
        .as_raw();
    let RawWindowHandle::UiKit(handle) = handle else {
        unreachable!("iOS windows are UIKit views");
    };
    // SAFETY: the handle points at the window's live root view, used on the main thread.
    let view = unsafe { handle.ui_view.cast::<UIView>().as_ref() };
    let (sender, mut pinches) = mpsc::unbounded();
    let target = PinchTarget::alloc(mtm).set_ivars(PinchTargetIvars {
        sender,
        last_scale: Cell::new(1.),
    });
    let target: Retained<PinchTarget> = unsafe { msg_send![super(target), init] };
    // SAFETY: `target` implements the `pinch:` action.
    let recognizer = unsafe {
        UIPinchGestureRecognizer::initWithTarget_action(
            UIPinchGestureRecognizer::alloc(mtm),
            Some(&target),
            Some(sel!(pinch:)),
        )
    };
    // Touches end in the view as they happen: a tap is not held back while the
    // recognizer waits to see whether a pinch begins.
    recognizer.setDelaysTouchesEnded(false);
    view.addGestureRecognizer(&recognizer);
    // A recognizer does not retain its target; the window and app live
    // together, so the target does too.
    std::mem::forget(target);
    cx.spawn_in(window, async move |_, cx| {
        while let Some(pinch) = pinches.next().await {
            if cx
                .update(|window, cx| {
                    window.dispatch_event(PlatformInput::Pinch(pinch), cx)
                })
                .is_err()
            {
                break;
            }
        }
    })
}
