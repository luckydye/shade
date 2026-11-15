//! Android entry point: `android-activity` loads the library and calls
//! `android_main` on its native thread, which runs the app until the
//! activity is destroyed.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Context, Entity, Subscription, Window};
use gpui_android::android::jni as platform;
use gpui_android::android_activity::AndroidApp;
use jni::{jni_sig, jni_str, objects::JValue};
use shade_gpui::store::Store;

/// Set once the app runs in this process (see `android_main`).
static STARTED: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("shade"),
    );
    // Android may recreate the activity in this process (a configuration or
    // asset change apps cannot handle themselves, common right after an
    // install) and call `android_main` again. GPUI and the core run once per
    // process: the first run relaunches the app in a fresh process instead.
    if STARTED.swap(true, Ordering::SeqCst) {
        log::info!("activity recreated: the running app relaunches it");
        return;
    }
    // Panics go to logcat instead of aborting silently.
    platform::install_panic_hook();
    let internal = app
        .internal_data_path()
        .expect("Android provides an internal data path");
    platform::init_platform(&app);
    acquire_multicast_lock();
    let shared = platform::shared_platform().expect("the platform was just initialised");
    // `run` blocks in the platform's event loop until the activity ends.
    crate::run(
        shade_app::AppPaths::android(&internal, &shared_storage_dir()),
        gpui::Application::with_platform(shared.into_rc()),
    );
    // The activity is gone. Unless the app was closed, it is being recreated:
    // launch it anew, in the fresh process that ending this one leaves for it.
    if !activity_is_finishing() {
        relaunch();
    }
    // `_exit`, not `exit`: static destructors would run under Android's
    // still-running render threads and abort.
    // SAFETY: ends the process; nothing runs afterwards.
    unsafe { libc::_exit(0) }
}

/// Whether the activity was closed for good rather than recreated.
fn activity_is_finishing() -> bool {
    platform::with_env(|env| {
        let activity = platform::activity(env)?;
        env.call_method(&activity, jni_str!("isFinishing"), jni_sig!("()Z"), &[])
            .and_then(|v| v.z())
            .map_err(|e| e.to_string())
    })
    .expect("failed to ask whether the activity is finishing")
}

/// Start the app's launcher activity in a new task.
fn relaunch() {
    // `Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK`.
    const NEW_CLEAR_TASK: i32 = 0x1000_0000 | 0x0000_8000;
    platform::with_env(|env| {
        let activity = platform::activity(env)?;
        let context = env
            .call_method(
                &activity,
                jni_str!("getApplicationContext"),
                jni_sig!("()Landroid/content/Context;"),
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        let package = env
            .call_method(
                &context,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        let manager = env
            .call_method(
                &context,
                jni_str!("getPackageManager"),
                jni_sig!("()Landroid/content/pm/PackageManager;"),
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        let intent = env
            .call_method(
                &manager,
                jni_str!("getLaunchIntentForPackage"),
                jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&package)],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        env.call_method(
            &intent,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(NEW_CLEAR_TASK)],
        )
        .map_err(|e| e.to_string())?;
        env.call_method(
            &context,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .expect("failed to relaunch the app");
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

/// The permission to read photos in shared storage: `READ_MEDIA_IMAGES` from
/// Android 13, `READ_EXTERNAL_STORAGE` before.
fn photos_permission(env: &mut jni::Env) -> Result<&'static str, String> {
    let sdk = env
        .get_static_field(
            jni_str!("android/os/Build$VERSION"),
            jni_str!("SDK_INT"),
            jni_sig!("I"),
        )
        .and_then(|v| v.i())
        .map_err(|e| e.to_string())?;
    Ok(match sdk >= 33 {
        true => "android.permission.READ_MEDIA_IMAGES",
        false => "android.permission.READ_EXTERNAL_STORAGE",
    })
}

/// Whether the app may read the photos in shared storage.
pub fn has_photos_access() -> bool {
    platform::with_env(|env| {
        let activity = platform::activity(env)?;
        let name = photos_permission(env)?;
        let permission = env.new_string(name).map_err(|e| e.to_string())?;
        let status = env
            .call_method(
                &activity,
                jni_str!("checkSelfPermission"),
                jni_sig!("(Ljava/lang/String;)I"),
                &[JValue::Object(&permission)],
            )
            .and_then(|v| v.i())
            .map_err(|e| e.to_string())?;
        // `PackageManager.PERMISSION_GRANTED`.
        Ok(status == 0)
    })
    .expect("failed to check the photos permission")
}

/// Ask for [`has_photos_access`]. Android shows its dialog over the app, which
/// pauses it; the answer is read when the window is active again.
pub fn request_photos_access() {
    platform::with_env(|env| {
        let activity = platform::activity(env)?;
        let name = photos_permission(env)?;
        let permission = env.new_string(name).map_err(|e| e.to_string())?;
        let permissions = env
            .new_object_array(1, jni_str!("java/lang/String"), &permission)
            .map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("requestPermissions"),
            jni_sig!("([Ljava/lang/String;I)V"),
            &[JValue::Object(&permissions), JValue::Int(0)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .expect("failed to request the photos permission");
}

/// Shared storage (`/storage/emulated/0` on most devices), where the camera
/// saves photos (in `DCIM/`).
fn shared_storage_dir() -> std::path::PathBuf {
    platform::with_env(|env| {
        let dir = env
            .call_static_method(
                jni_str!("android/os/Environment"),
                jni_str!("getExternalStorageDirectory"),
                jni_sig!("()Ljava/io/File;"),
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        let path = env
            .call_method(
                &dir,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|e| e.to_string())?;
        Ok(std::path::PathBuf::from(platform::get_string(env, &path)))
    })
    .expect("failed to resolve shared storage")
}

/// Ask for the photos permission if the app lacks it, and rescan the pictures
/// library once it is granted (seen when the app is active again after the
/// permission dialog).
pub fn watch_photos_access(
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut Context<crate::app::MobileApp>,
) -> Subscription {
    let mut granted = has_photos_access();
    if !granted {
        request_photos_access();
    }
    let store = store.clone();
    cx.observe_window_activation(window, move |_, window, cx| {
        if granted || !window.is_window_active() {
            return;
        }
        granted = has_photos_access();
        if granted {
            store.update(cx, |s, cx| s.refresh_library("pictures".into(), cx));
        }
    })
}
