//! Windows: make the inspector's window a tool palette of the main window.
//! The main window becomes its owner, so it always stays above it and
//! minimizes and restores with it (the role `WindowKind::Floating` plays on
//! macOS, which gpui does not implement on Windows). It also loses its
//! maximize box, so neither a caption double click nor Win+Up maximizes it.

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// `GWLP_HWNDPARENT`: on a top-level window, its owner.
const GWLP_HWNDPARENT: i32 = -8;
const GWL_STYLE: i32 = -16;
const WS_MAXIMIZEBOX: isize = 0x0001_0000;

#[link(name = "user32")]
extern "system" {
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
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

/// Make `window` a palette owned by `owner`.
pub fn make_palette(window: &Window, owner: isize) {
    let hwnd = hwnd(window);
    // SAFETY: both handles belong to live top-level windows of this process.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !WS_MAXIMIZEBOX);
    }
}
