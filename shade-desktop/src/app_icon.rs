//! Dock icon. A bundled app gets it from `Info.plist`; a bare binary (as run
//! by `task dev`) would show the generic executable icon, so set it at launch.

#[cfg(target_os = "macos")]
pub fn set_dock_icon() {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    const ICON: &[u8] = include_bytes!("../../shade-gpui/assets/Shade.icns");
    let mtm = MainThreadMarker::new().expect("the dock icon is set on the main thread");
    let data = NSData::with_bytes(ICON);
    let image = NSImage::initWithData(NSImage::alloc(), &data)
        .expect("Shade.icns is a valid image");
    // SAFETY: called on the main thread with a valid image.
    unsafe {
        NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image))
    };
}

#[cfg(not(target_os = "macos"))]
pub fn set_dock_icon() {}
