//! Shade for touch devices (iOS). Shares state and logic with the desktop app
//! through `shade-gpui`; every view here is designed for touch input.

mod alert;
mod app;
mod editor;
mod library;

fn main() {
    env_logger::init();
    let paths = app_paths_from_args();
    let remote_control_info = paths
        .config_dir
        .join(shade_app::remote_control::SERVER_INFO_FILE);
    let (core, messages) = shade_gpui::core::Core::start(paths);
    shade_gpui::remote_control::start(&core, remote_control_info);
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            // Light status bar content: both screens put dark imagery under it.
            #[cfg(target_os = "ios")]
            gpui_ios::ios::set_status_bar_style(gpui_ios::StatusBarContentStyle::Light);
            app::MobileApp::open_window(core, messages, cx);
            cx.activate(true);
        });
}

/// `Shade [--data-dir <dir>]`: on iOS the app container by default; elsewhere
/// (running the touch UI on a desktop while developing) `--data-dir` is required.
fn app_paths_from_args() -> shade_app::AppPaths {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        #[cfg(target_os = "ios")]
        [] => shade_app::AppPaths::ios().expect("failed to resolve iOS app paths"),
        [flag, dir] if flag == "--data-dir" => {
            let dir = std::path::PathBuf::from(dir);
            shade_app::AppPaths {
                config_dir: dir.join("config"),
                pictures_dir: dir.join("Pictures"),
            }
        }
        _ => panic!("usage: Shade [--data-dir <dir>]"),
    }
}
