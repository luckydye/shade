mod actions;
mod adjustments;
mod app;
mod app_icon;
mod canvas;
mod core;
mod drag_out;
mod inspector_state;
mod layer_tools;
mod media;
mod overlays;
mod presets;
mod remote_control;
mod session;
mod status;
mod store;
mod theme;
mod toasts;
mod views;

fn main() {
    env_logger::init();
    let (paths, remote_control_info) = app_paths_from_args();
    let (core, messages) = core::Core::start(paths);
    remote_control::start(&core, remote_control_info);
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            actions::init(cx);
            app_icon::set_dock_icon();
            app::ShadeApp::open_window(core, messages, cx);
            cx.activate(true);
        });
}

/// `Shade [--data-dir <dir>]`: with `--data-dir`, config, databases and the
/// built-in pictures library live under `<dir>` instead of the user's desktop dirs.
/// Also returns where to publish the remote-control discovery file.
fn app_paths_from_args() -> (shade_app::AppPaths, std::path::PathBuf) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        #[cfg(not(target_os = "ios"))]
        [] => (
            shade_app::AppPaths::desktop().expect("failed to resolve desktop app paths"),
            shade_app::remote_control::desktop_server_info_path()
                .expect("failed to resolve the remote control discovery path"),
        ),
        #[cfg(target_os = "ios")]
        [] => with_info_in_config_dir(
            shade_app::AppPaths::ios().expect("failed to resolve iOS app paths"),
        ),
        [flag, dir] if flag == "--data-dir" => {
            let dir = std::path::PathBuf::from(dir);
            with_info_in_config_dir(shade_app::AppPaths {
                config_dir: dir.join("config"),
                pictures_dir: dir.join("Pictures"),
            })
        }
        _ => panic!("usage: Shade [--data-dir <dir>]"),
    }
}

fn with_info_in_config_dir(paths: shade_app::AppPaths) -> (shade_app::AppPaths, std::path::PathBuf) {
    let info = paths
        .config_dir
        .join(shade_app::remote_control::SERVER_INFO_FILE);
    (paths, info)
}
