mod actions;
mod adjustments;
mod app;
mod canvas;
mod core;
mod overlays;
mod store;
mod theme;
mod views;

fn main() {
    env_logger::init();
    let paths = app_paths_from_args();
    let (core, messages) = core::Core::start(paths);
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        actions::init(cx);
        app::ShadeApp::open_window(core, messages, cx);
        cx.activate(true);
    });
}

/// `shade-gpui [--data-dir <dir>]`: with `--data-dir`, config, databases and the
/// built-in pictures library live under `<dir>` instead of the user's desktop dirs.
fn app_paths_from_args() -> shade_app::AppPaths {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => shade_app::AppPaths::desktop().expect("failed to resolve desktop app paths"),
        [flag, dir] if flag == "--data-dir" => {
            let dir = std::path::PathBuf::from(dir);
            shade_app::AppPaths {
                config_dir: dir.join("config"),
                pictures_dir: dir.join("Pictures"),
            }
        }
        _ => panic!("usage: shade-gpui [--data-dir <dir>]"),
    }
}
