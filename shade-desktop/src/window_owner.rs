//! Windows: keep the inspector's window above the main window by making the
//! main window its owner. An owned window always stays above its owner and
//! minimizes and restores with it (the role `WindowKind::Floating` plays on
//! macOS, which gpui does not implement on Windows).

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// `GWLP_HWNDPARENT`: on a top-level window, its owner.
const GWLP_HWNDPARENT: i32 = -8;

#[link(name = "user32")]
extern "system" {
    fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
}

pub fn hwnd(window: &Window) -> isize {
    // Not gpui's inherent `Window::window_handle`, which is its own id.
    match HasWindowHandle::window_handle(window)
        .expect("window has a native handle")
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => handle.hwnd.get(),
        other => panic!("not a Win32 window: {other:?}"),
    }
}

/// Make `owner` the owner of `window`.
pub fn set_owner(window: &Window, owner: isize) {
    // SAFETY: both handles belong to live top-level windows of this process.
    unsafe {
        SetWindowLongPtrW(hwnd(window), GWLP_HWNDPARENT, owner);
    }
}
