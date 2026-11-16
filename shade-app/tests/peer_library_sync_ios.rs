//! The whole library sync flow against the Shade app in the iOS simulator: a
//! desktop app pulls the phone's pictures, the phone is suspended mid-sync (as
//! when it locks), and the desktop must give up instead of hanging, then
//! resume once the phone is back.
//!
//! Needs a booted simulator with the app installed: run
//! `scripts/test-peer-sync-ios.sh`.

use shade_app::{App, AppEvent, AppHost, AppPaths, PairingRequest, PreviewFrame};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BUNDLE_ID: &str = "com.tihav.shade";
const PICTURE_COUNT: usize = 24;
/// Suspend the phone once this many pictures were downloaded.
const SUSPEND_AT: u64 = 4;

/// The desktop's host: records sync progress and suspends the phone at
/// [`SUSPEND_AT`], synchronously, so the next download is the one cut off.
struct DesktopHost {
    simulator: String,
    phone_pid: Mutex<Option<u32>>,
    suspended: AtomicBool,
    progress: Mutex<Vec<(u64, u64)>>,
}

impl AppHost for DesktopHost {
    fn emit(&self, event: AppEvent) {
        let AppEvent::LibrarySyncProgress { total, completed, .. } = event else {
            return;
        };
        self.progress.lock().unwrap().push((completed, total));
        if completed >= SUSPEND_AT && !self.suspended.swap(true, Ordering::SeqCst) {
            let pid = self.phone_pid.lock().unwrap().expect("phone launched");
            suspend_phone(&self.simulator, pid);
        }
    }
    fn preview_frame(&self, _frame: PreviewFrame) {}
    fn confirm_peer_pairing(&self, _request: PairingRequest) -> bool {
        true
    }
}

/// Send the app to the background and freeze it, as iOS does when the phone
/// locks: the process stays, its sockets stay open, nothing answers.
fn suspend_phone(simulator: &str, pid: u32) {
    simctl(&["launch", simulator, "com.apple.Preferences"]);
    signal(pid, "-STOP");
}

fn resume_phone(simulator: &str, pid: u32) {
    signal(pid, "-CONT");
    simctl(&["launch", simulator, BUNDLE_ID]);
}

fn signal(pid: u32, signal: &str) {
    let status = Command::new("kill").args([signal, &pid.to_string()]).status().unwrap();
    assert!(status.success(), "kill {signal} {pid}");
}

fn simctl(args: &[&str]) -> String {
    let output = Command::new("xcrun").arg("simctl").args(args).output().unwrap();
    assert!(
        output.status.success(),
        "simctl {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn random_secret_key() -> iroh::SecretKey {
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    iroh::SecretKey::from_bytes(&bytes)
}

/// A few MB of noise, so a download takes a moment.
fn write_picture(path: &Path, seed: u32) {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    image::RgbImage::from_fn(2400, 1600, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [r, g, b, _] = state.to_le_bytes();
        image::Rgb([r, g, b])
    })
    .save(path)
    .expect("write picture");
}

async fn wait_for(what: &str, timeout: Duration, mut done: impl AsyncFnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + timeout;
    while !done().await {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn synced_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the iOS simulator: scripts/test-peer-sync-ios.sh"]
async fn sync_resumes_after_phone_is_suspended() {
    let simulator = std::env::var("SHADE_IOS_SIMULATOR").expect("SHADE_IOS_SIMULATOR");

    // The phone: pictures in its library, the desktop already paired (the
    // pairing dialog would wait for a tap).
    let phone_key = random_secret_key();
    let desktop_key = random_secret_key();
    let phone_id = phone_key.public().to_string();
    let container = PathBuf::from(simctl(&["get_app_container", &simulator, BUNDLE_ID, "data"]));
    let phone_pictures = container.join("Documents");
    std::fs::create_dir_all(&phone_pictures).unwrap();
    let names: Vec<String> = (0..PICTURE_COUNT).map(|i| format!("phone-{i:02}.jpg")).collect();
    for (i, name) in names.iter().enumerate() {
        write_picture(&phone_pictures.join(name), i as u32);
    }
    let mut phone_config = shade_io::AppConfig {
        p2p_secret_key: Some(phone_key.to_bytes()),
        ..Default::default()
    };
    shade_io::pair_peer(&mut phone_config, &desktop_key.public().to_string(), Some("Desktop"));
    shade_io::save_app_config(&container.join("Library/Application Support/shade"), &phone_config)
        .unwrap();
    let launched = simctl(&["launch", &simulator, BUNDLE_ID]);
    let phone_pid: u32 = launched.rsplit(' ').next().unwrap().parse().expect("launch prints the pid");

    // The desktop.
    let root = std::env::temp_dir().join(format!("shade-desktop-{}", uuid::Uuid::new_v4()));
    let paths = AppPaths { config_dir: root.join("config"), pictures_dir: root.join("Pictures") };
    std::fs::create_dir_all(&paths.pictures_dir).unwrap();
    shade_io::save_app_config(
        &paths.config_dir,
        &shade_io::AppConfig { p2p_secret_key: Some(desktop_key.to_bytes()), ..Default::default() },
    )
    .unwrap();
    let host = Arc::new(DesktopHost {
        simulator: simulator.clone(),
        phone_pid: Mutex::new(Some(phone_pid)),
        suspended: AtomicBool::new(false),
        progress: Mutex::new(Vec::new()),
    });
    let desktop = App::start(host.clone(), paths.clone()).await.expect("start desktop");

    wait_for("desktop to discover the phone", Duration::from_secs(60), async || {
        let snapshot = desktop.get_local_peer_discovery_snapshot().await.unwrap();
        snapshot.peers.iter().any(|peer| peer.endpoint_id == phone_id)
    })
    .await;
    desktop.pair_peer_device(phone_id.clone()).await.expect("pair");
    wait_for("the phone to share its pictures", Duration::from_secs(60), async || {
        desktop.list_peer_pictures(&phone_id).await.is_ok_and(|p| p.len() == PICTURE_COUNT)
    })
    .await;

    let library_id = shade_io::peer_library_id(&phone_id);
    let sync_dir = paths.library_sync_dir(&library_id).unwrap();
    desktop.set_library_mode(library_id.clone(), "sync", None).unwrap();

    // The phone is suspended mid-sync: the sync fails and clears its progress.
    wait_for("the phone to be suspended", Duration::from_secs(60), async || {
        host.suspended.load(Ordering::SeqCst)
    })
    .await;
    wait_for("the sync to give up", Duration::from_secs(90), async || {
        host.progress.lock().unwrap().last() == Some(&(0, 0))
    })
    .await;
    let synced_before = synced_names(&sync_dir).len();
    assert!(
        (SUSPEND_AT as usize..PICTURE_COUNT).contains(&synced_before),
        "{synced_before} pictures synced before the phone was suspended"
    );

    // Back on: the retry resumes where it stopped and completes.
    host.progress.lock().unwrap().clear();
    resume_phone(&simulator, phone_pid);
    wait_for("the sync to complete", Duration::from_secs(120), async || {
        host.progress.lock().unwrap().last()
            == Some(&(PICTURE_COUNT as u64, PICTURE_COUNT as u64))
    })
    .await;
    let resumed_from = host.progress.lock().unwrap().first().copied().unwrap().0;
    assert!(resumed_from >= synced_before as u64, "resumed at {resumed_from}, not from scratch");
    let mut synced = synced_names(&sync_dir);
    synced.sort();
    assert_eq!(synced, names);
    for name in &names {
        assert_eq!(
            std::fs::read(sync_dir.join(name)).unwrap(),
            std::fs::read(phone_pictures.join(name)).unwrap(),
            "{name} synced intact"
        );
    }
    simctl(&["terminate", &simulator, BUNDLE_ID]);
}
