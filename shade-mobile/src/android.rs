//! Android entry point: `android-activity` loads the library and calls
//! `android_main` on its native thread, which runs the app until the
//! activity is destroyed.

use gpui_android::android::jni as platform;
use gpui_android::android_activity::AndroidApp;
use jni::{jni_sig, jni_str, objects::JValue};

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("shade"),
    );
    // Panics go to logcat instead of aborting silently.
    platform::install_panic_hook();
    let internal = app
        .internal_data_path()
        .expect("Android provides an internal data path");
    let external = app
        .external_data_path()
        .expect("Android provides an external data path");
    platform::init_platform(&app);
    acquire_multicast_lock();
    let shared = platform::shared_platform().expect("the platform was just initialised");
    // `run` blocks in the platform's event loop until the activity ends.
    crate::run(
        shade_app::AppPaths::android(&internal, &external),
        gpui::Application::with_platform(shared.into_rc()),
    );
    // Android may recreate the activity in this process (a configuration or
    // asset change it does not let apps handle), calling `android_main` again.
    // GPUI and the core run once per process, so end it: the activity then
    // starts over in a fresh one. `_exit`, not `exit`: static destructors
    // would run under Android's still-running render threads and abort.
    // SAFETY: ends the process; nothing runs afterwards.
    unsafe { libc::_exit(0) }
}

/// Let multicast in: Android drops incoming multicast on Wi-Fi unless an app
/// holds a `WifiManager.MulticastLock`, and finding peers on the local network
/// (mDNS) needs it. Held for the life of the process.
fn acquire_multicast_lock() {
    platform::with_env(|env| {
        let activity = platform::activity(env)?;
        let wifi = env.new_string("wifi").map_err(|e| e.to_string())?;
        let manager = env
            .call_method(
                &activity,
                jni_str!("getSystemService"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&wifi)],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        let tag = env.new_string("shade-peers").map_err(|e| e.to_string())?;
        let lock = env
            .call_method(
                &manager,
                jni_str!("createMulticastLock"),
                jni_sig!(
                    "(Ljava/lang/String;)Landroid/net/wifi/WifiManager$MulticastLock;"
                ),
                &[JValue::Object(&tag)],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        env.call_method(&lock, jni_str!("acquire"), jni_sig!("()V"), &[])
            .map_err(|e| e.to_string())?;
        // A collected lock is released: keep it referenced for good.
        std::mem::forget(env.new_global_ref(&lock).map_err(|e| e.to_string())?);
        Ok(())
    })
    .expect("failed to acquire the Wi-Fi multicast lock");
}
