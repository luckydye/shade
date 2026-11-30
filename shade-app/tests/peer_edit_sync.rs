//! Two real apps on the local network: an edit made on a peer's picture must
//! reach the picture's host.

use shade_app::{App, AppEvent, AppHost, AppPaths, PairingRequest, PreviewFrame};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct AutoConfirm;

impl AppHost for AutoConfirm {
    fn emit(&self, _event: AppEvent) {}
    fn preview_frame(&self, _frame: PreviewFrame) {}
    fn confirm_peer_pairing(&self, _request: PairingRequest) -> bool {
        true
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shade-{label}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn app_paths(label: &str) -> AppPaths {
    let root = temp_dir(label);
    let paths = AppPaths { config_dir: root.join("config"), pictures_dir: root.join("Pictures") };
    std::fs::create_dir_all(&paths.pictures_dir).expect("create pictures dir");
    paths
}

async fn start(paths: AppPaths) -> Arc<App> {
    App::start(Arc::new(AutoConfirm), paths, "test".into()).await.expect("start app")
}

async fn wait_for<T, F: std::future::Future<Output = Option<T>>>(what: &str, mut check: impl FnMut() -> F) -> T {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(value) = check().await {
            return value;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_and_ratings_sync_between_host_and_peer() {
    let host_paths = app_paths("host");
    let photo = host_paths.pictures_dir.join("photo.png");
    image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 * 4, y as u8 * 5, 128]))
        .save(&photo)
        .expect("write photo");
    let host = start(host_paths).await;
    let peer = start(app_paths("peer")).await;

    // The host's grid shows the picture (registering its fingerprint) and its
    // editor has it open.
    let photo_path = photo.to_str().expect("utf-8 path");
    host.load_thumbnail_bytes(photo_path).await.expect("host thumbnail");
    host.open_image(photo_path).await.expect("host opens photo");

    let host_id = host.get_local_peer_discovery_snapshot().await.expect("p2p").local_endpoint_id;
    wait_for("peer to discover host", || {
        let peer = peer.clone();
        let host_id = host_id.clone();
        async move {
            let snapshot = peer.get_local_peer_discovery_snapshot().await.expect("p2p");
            snapshot.peers.iter().any(|p| p.endpoint_id == host_id).then_some(())
        }
    })
    .await;
    peer.pair_peer_device(host_id.clone()).await.expect("pair");

    let pictures = peer.list_peer_pictures(&host_id).await.expect("list host pictures");
    let picture = pictures.iter().find(|p| p.name == "photo.png").expect("photo is shared");
    let opened = peer
        .open_image(&shade_io::peer_media_path(&host_id, &picture.id))
        .await
        .expect("open peer picture");
    let fingerprint = opened.fingerprint.expect("opened image has a fingerprint");
    peer.edit(|st| st.add_layer(shade_app::editor::NewLayerKind::Adjustment)).await.expect("edit");
    let edit_id = peer
        .load_latest_edit_version(&fingerprint)
        .await
        .expect("load peer edit")
        .expect("peer stored its edit")
        .id;

    host.wake_peer_sync();
    let synced = wait_for("host to pull the peer's edit", || {
        let host = host.clone();
        let fingerprint = fingerprint.clone();
        async move {
            host.wake_peer_sync();
            host.load_latest_edit_version(&fingerprint).await.expect("load host edit")
        }
    })
    .await;
    assert_eq!(synced.id, edit_id);

    // The host's own library shows the picture as edited.
    let listing = host.list_media_items("pictures").await.expect("list host library");
    let item = listing
        .items
        .iter()
        .find(|item| item.name == "photo.png")
        .expect("photo in host library");
    assert_eq!(item.latest_snapshot_id.as_deref(), Some(edit_id.as_str()));
    // The host's editor shows the peer's version instead of its stale one.
    assert_eq!(host.editor().current_snapshot_id.as_deref(), Some(edit_id.as_str()));

    // A rating set on the host shows on the peer's listing of the host's library.
    host.set_media_rating(fingerprint.clone(), Some(4)).await.expect("rate on host");
    let library_id = format!("peer:{host_id}");
    let rating = wait_for("peer to pull the host's rating", || {
        let peer = peer.clone();
        let library_id = library_id.clone();
        async move {
            peer.wake_peer_sync();
            let listing = peer.list_media_items(&library_id).await.expect("list peer library");
            listing.items.into_iter().find(|item| item.name == "photo.png").and_then(|item| item.rating)
        }
    })
    .await;
    assert_eq!(rating, 4);
}
