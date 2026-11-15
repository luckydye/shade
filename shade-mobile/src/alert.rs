//! Questions to the user as native alerts. GPUI's mobile platforms have no
//! native prompt (GPUI would draw its own), so on iOS this presents a
//! `UIAlertController` and on Android an `AlertDialog`; elsewhere (the touch
//! UI on a desktop while developing) GPUI's prompt is native already.

use futures::channel::oneshot;
use gpui::{App, Window};

/// Ask `message` with buttons `answers`; resolves to the chosen index.
#[cfg(target_os = "ios")]
pub fn ask(
    window: &Window,
    message: &str,
    answers: &[&str],
    _: &mut App,
) -> oneshot::Receiver<usize> {
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use std::rc::Rc;

    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_foundation::NSString;
    use objc2_ui_kit::{
        UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle,
        UIView,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let mtm = MainThreadMarker::new().expect("alerts are shown on the main thread");
    // The trait's handle, not GPUI's inherent `Window::window_handle`.
    let handle = HasWindowHandle::window_handle(window)
        .expect("an open window has a handle")
        .as_raw();
    let RawWindowHandle::UiKit(handle) = handle else {
        unreachable!("iOS windows are UIKit views");
    };
    // SAFETY: the handle points at the window's live root view, used on the main thread.
    let view = unsafe { handle.ui_view.cast::<UIView>().as_ref() };
    let root = view
        .window()
        .and_then(|window| window.rootViewController())
        .expect("the GPUI window has a root view controller");

    let (sender, receiver) = oneshot::channel();
    let sender = Rc::new(RefCell::new(Some(sender)));
    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        None,
        Some(&NSString::from_str(message)),
        UIAlertControllerStyle::Alert,
        mtm,
    );
    for (index, answer) in answers.iter().enumerate() {
        let sender = sender.clone();
        let handler = RcBlock::new(move |_: NonNull<UIAlertAction>| {
            let sender = sender
                .borrow_mut()
                .take()
                .expect("an alert is answered once");
            // The asker may be gone (window closed); nothing waits then.
            let _ = sender.send(index);
        });
        let action = UIAlertAction::actionWithTitle_style_handler(
            Some(&NSString::from_str(answer)),
            UIAlertActionStyle::Default,
            Some(&handler),
            mtm,
        );
        alert.addAction(&action);
    }
    root.presentViewController_animated_completion(&alert, true, None);
    receiver
}

/// Ask `message` with buttons `answers`; resolves to the chosen index.
#[cfg(target_os = "android")]
pub fn ask(
    _: &Window,
    message: &str,
    answers: &[&str],
    _: &mut App,
) -> oneshot::Receiver<usize> {
    crate::android::ask(message, answers)
}

/// Ask `message` with buttons `answers`; resolves to the chosen index.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn ask(
    window: &mut Window,
    message: &str,
    answers: &[&str],
    cx: &mut App,
) -> oneshot::Receiver<usize> {
    window.prompt(gpui::PromptLevel::Info, message, None, answers, cx)
}
