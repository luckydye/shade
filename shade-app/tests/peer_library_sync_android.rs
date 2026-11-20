//! The whole library sync flow against the Shade app on an Android device: a
//! desktop app pulls the phone's pictures and the phone is put away mid-sync:
//! its user switches to other apps and locks it. Android freezes apps in the
//! background soon after; the peer sync service must keep the app running, so
//! the sync goes on, and stop once the peer is done.
//!
//! Runs on the device itself, next to the app (the shell user can lock the
//! screen, tap and inspect services): `scripts/test-peer-sync-android.sh`.

mod common;

use common::{synced_names, wait_for, write_picture};
use shade_app::{App, AppEvent, AppHost, AppPaths, PairingRequest, PreviewFrame};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PACKAGE: &str = "com.tihav.shade";
/// Enough that the sync outlasts Android's 10 s delay before freezing an app.
const PICTURE_COUNT: usize = 150;
/// Put the phone away once this many pictures were downloaded.
const PUT_AWAY_AT: u64 = 4;
const PICTURES_DIR: &str = "/sdcard/DCIM/ShadeSyncTest";

/// The desktop's host: records sync progress and puts the phone away at
/// [`PUT_AWAY_AT`].
struct DesktopHost {
    put_away: AtomicBool,
    progress: Mutex<Vec<(u64, u64)>>,
}

impl AppHost for DesktopHost {
    fn emit(&self, event: AppEvent) {
        let AppEvent::LibrarySyncProgress { total, completed, .. } = event else {
            return;
        };
        self.progress.lock().unwrap().push((completed, total));
        if completed >= PUT_AWAY_AT && !self.put_away.swap(true, Ordering::SeqCst) {
            put_phone_away();
        }
    }
    fn preview_frame(&self, _frame: PreviewFrame) {}
    fn confirm_peer_pairing(&self, _request: PairingRequest) -> bool {
        true
    }
}

fn shell(args: &[&str]) -> String {
    let output = Command::new(args[0]).args(&args[1..]).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Switch to two other apps (Shade is then neither the shown nor the previous
/// app, so Android may freeze it) and lock the phone.
fn put_phone_away() {
    shell(&["am", "start", "-W", "-a", "android.settings.SETTINGS"]);
    shell(&["am", "start", "-W", "-a", "android.intent.action.DIAL"]);
    shell(&["input", "keyevent", "KEYCODE_SLEEP"]);
}

fn service_running() -> bool {
    shell(&["dumpsys", "activity", "services", PACKAGE]).contains("PeerSyncService")
}

/// Tap the "Pair" button of the app's pairing dialog, once it shows.
fn tap_pair() -> bool {
    let dump = "/data/local/tmp/shade-ui.xml";
    shell(&["uiautomator", "dump", dump]);
    let ui = std::fs::read_to_string(dump).unwrap();
    let Some(button) = ui.find("text=\"Pair\"") else {
        return false;
    };
    // bounds="[x1,y1][x2,y2]"
    let bounds = &ui[button..];
    let bounds = &bounds[bounds.find("bounds=\"").unwrap() + 8..];
    let numbers: Vec<i32> = bounds[..bounds.find('"').unwrap()]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|n| !n.is_empty())
        .map(|n| n.parse().unwrap())
        .collect();
    let (x, y) = ((numbers[0] + numbers[2]) / 2, (numbers[1] + numbers[3]) / 2);
    shell(&["input", "tap", &x.to_string(), &y.to_string()]);
    true
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs on an Android device: scripts/test-peer-sync-android.sh"]
async fn sync_continues_while_phone_is_put_away() {
    // The phone: pictures in its library (DCIM), the app freshly started.
    let _ = std::fs::remove_dir_all(PICTURES_DIR);
    std::fs::create_dir_all(PICTURES_DIR).unwrap();
    let names: Vec<String> = (0..PICTURE_COUNT).map(|i| format!("phone-{i:02}.jpg")).collect();
    for (i, name) in names.iter().enumerate() {
        write_picture(&Path::new(PICTURES_DIR).join(name), i as u32);
    }
    shell(&["am", "force-stop", PACKAGE]);
    shell(&["input", "keyevent", "KEYCODE_WAKEUP"]);
    shell(&["wm", "dismiss-keyguard"]);
    shell(&["am", "start", "-W", "-n", &format!("{PACKAGE}/dev.gpui.mobile.GpuiInputActivity")]);
    let phone_name = shell(&["settings", "get", "global", "device_name"]);

    // The desktop.
    let root = Path::new("/data/local/tmp").join(format!("shade-desktop-{}", uuid::Uuid::new_v4()));
    let paths = AppPaths { config_dir: root.join("config"), pictures_dir: root.join("Pictures") };
    std::fs::create_dir_all(&paths.pictures_dir).unwrap();
    let host = Arc::new(DesktopHost { put_away: AtomicBool::new(false), progress: Mutex::new(Vec::new()) });
    let desktop = App::start(host.clone(), paths.clone(), "Desktop".into()).await.expect("start desktop");

    // The phone advertises the name it was given in the system settings.
    let mut phone_id = String::new();
    wait_for(&format!("desktop to discover {phone_name}"), Duration::from_secs(60), async || {
        let snapshot = desktop.get_local_peer_discovery_snapshot().await.unwrap();
        let phone = snapshot.peers.into_iter().find(|peer| peer.name == phone_name);
        phone.map(|phone| phone_id = phone.endpoint_id).is_some()
    })
    .await;
    desktop.pair_peer_device(phone_id.clone()).await.expect("pair");
    // The first request asks the phone's user to pair.
    let listing = tokio::spawn({
        let desktop = desktop.clone();
        let phone_id = phone_id.clone();
        async move { desktop.list_peer_pictures(&phone_id).await }
    });
    wait_for("the pairing dialog", Duration::from_secs(30), async || tap_pair()).await;
    listing.await.unwrap().expect("the phone lists its pictures after pairing");
    // The phone's library may hold other pictures too.
    let mut shared = 0;
    wait_for("the phone to share the pictures", Duration::from_secs(120), async || {
        let pictures = desktop.list_peer_pictures(&phone_id).await.unwrap();
        shared = pictures.len();
        names.iter().all(|name| pictures.iter().any(|picture| &picture.name == name))
    })
    .await;

    let library_id = shade_io::peer_library_id(&phone_id);
    let sync_dir = paths.library_sync_dir(&library_id).unwrap();
    desktop.set_library_mode(library_id, "sync", None).unwrap();

    // The phone is put away mid-sync; the service keeps the app syncing.
    wait_for("the phone to be put away", Duration::from_secs(60), async || {
        host.put_away.load(Ordering::SeqCst)
    })
    .await;
    assert!(service_running(), "the peer sync service runs while syncing");
    wait_for("the sync to complete", Duration::from_secs(300), async || {
        host.progress.lock().unwrap().last() == Some(&(shared as u64, shared as u64))
    })
    .await;
    assert!(
        !host.progress.lock().unwrap().contains(&(0, 0)),
        "the sync never failed: {:?}",
        host.progress.lock().unwrap()
    );
    assert!(!shell(&["dumpsys", "power"]).contains("mWakefulness=Awake"), "still locked");
    assert_eq!(synced_names(&sync_dir).len(), shared);
    for name in &names {
        assert_eq!(
            std::fs::read(sync_dir.join(name)).unwrap(),
            std::fs::read(Path::new(PICTURES_DIR).join(name)).unwrap(),
            "{name} synced intact"
        );
    }

    // Done: the service stops once the peer stays idle.
    wait_for("the peer sync service to stop", Duration::from_secs(120), async || {
        !service_running()
    })
    .await;
    shell(&["input", "keyevent", "KEYCODE_WAKEUP"]);
    std::fs::remove_dir_all(PICTURES_DIR).unwrap();
}
