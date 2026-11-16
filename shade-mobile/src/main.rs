//! Entry point on iOS, and for running the touch UI on a desktop while
//! developing. Android enters through `android_main` (see `android.rs`).

fn main() {
    env_logger::init();
    shade_mobile::run(
        app_paths_from_args(),
        shade_app::local_device_name().expect("failed to read the device name"),
        gpui_platform::application(),
    );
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
