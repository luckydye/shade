//! Shade for touch devices (iOS, Android). Shares state and logic with the
//! desktop app through `shade-gpui`; every view here is designed for touch
//! input. `main.rs` starts it on iOS (and on a desktop while developing),
//! `android_main` on Android.

pub mod alert;
pub mod app;
pub mod editor;
pub mod library;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "ios")]
pub mod ios;

/// Start the core for `paths` and run the touch UI on `application`.
pub fn run(paths: shade_app::AppPaths, application: gpui::Application) {
    let remote_control_info = paths
        .config_dir
        .join(shade_app::remote_control::SERVER_INFO_FILE);
    let (core, messages) = shade_gpui::core::Core::start(paths);
    shade_gpui::remote_control::start(&core, remote_control_info);
    application
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            // Light status bar content: both screens put dark imagery under it.
            #[cfg(target_os = "ios")]
            gpui_ios::ios::set_status_bar_style(gpui_ios::StatusBarContentStyle::Light);
            #[cfg(target_os = "android")]
            gpui_android::set_system_chrome(&gpui_android::SystemChromeStyle {
                status_bar_color: Some(0x000000),
                status_bar_style: gpui_android::StatusBarContentStyle::Light,
                navigation_bar_color: Some(0x000000),
            });
            app::MobileApp::open_window(core, messages, cx);
            cx.activate(true);
        });
}
