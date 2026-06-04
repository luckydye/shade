mod batch;
mod camera_discovery;
mod channel_protocol;
mod channel_server;
mod collections;
mod config;
mod db;
mod dispatch;
mod edit_apply;
mod editor_state;
mod image_loaders;
mod layers;
mod masks;
mod media_libraries;
mod media_metadata;
mod open_image;
mod paths;
mod peers;
mod photos;
mod presets;
mod preview_channel;
mod preview_scheduler;
mod promise_drag;
mod remote_control;
mod render;
mod s3_scan;
mod shade_uri;
mod snapshots;
mod sync;
mod tagging_worker;
mod text_layers;
mod thumbnail_progress;

pub use channel_protocol::ChannelMessage;
pub use channel_server::{CoordinationChannel, CoordinationChannelService};
pub use preview_channel::{PreviewChannel, PreviewChannelService};

use tauri::Manager;

pub struct P2pState(
    pub tokio::sync::RwLock<Option<std::sync::Arc<shade_io::p2p::LocalPeerDiscovery>>>,
);
pub struct AwarenessStateHandle(
    pub std::sync::Arc<tokio::sync::Mutex<shade_io::p2p::AwarenessState>>,
);
pub struct PeerPairingState(pub std::sync::Arc<tokio::sync::Mutex<()>>);
pub struct RenderService(pub crossbeam_channel::Sender<render::RenderJob>);
pub struct ThumbnailService {
    pub raw_queue:
        std::sync::Arc<shade_io::ThumbnailQueue<shade_io::ThumbnailResponseSender>>,
    pub render_sender: crossbeam_channel::Sender<render::ThumbnailRenderJob>,
    pub decode_semaphore: std::sync::Arc<tokio::sync::Semaphore>,
}
pub struct ThumbnailProgressService(
    pub std::sync::Arc<thumbnail_progress::ThumbnailProgress>,
);
pub type ThumbnailCancellationMap =
    std::collections::HashMap<String, tokio::sync::oneshot::Sender<()>>;
pub struct ThumbnailCancellationRegistry(pub std::sync::Mutex<ThumbnailCancellationMap>);
pub struct LibraryScanService(pub std::sync::Arc<shade_io::LibraryScanService>);
pub struct S3LibraryScanService(pub std::sync::Arc<shade_io::S3LibraryScanService>);
pub struct LibrarySyncSchedulerService(pub sync::LibrarySyncScheduler);
pub struct CameraDiscoveryService(pub std::sync::Arc<shade_io::CameraDiscoveryService>);
pub struct CameraThumbnailService(pub std::sync::Arc<shade_io::CameraThumbnailService>);
pub struct ThumbnailCacheDb(pub std::sync::Arc<shade_io::ThumbnailCacheDb>);

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(photos::init())
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("shade", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let response = shade_uri::serve_shade_uri(&app, request).await;
                responder.respond(response);
            });
        })
        .manage(CoordinationChannelService(CoordinationChannel::new()))
        .manage(PreviewChannelService(PreviewChannel::new()))
        .manage(P2pState(tokio::sync::RwLock::new(None)))
        .manage(remote_control::RemoteControlState::default())
        .manage(std::sync::Mutex::new(editor_state::EditorState::default()))
        .manage(RenderService(render::spawn_render_worker()))
        .manage(ThumbnailService {
            raw_queue: shade_io::spawn_thumbnail_workers(1),
            render_sender: render::spawn_thumbnail_render_worker(),
            decode_semaphore: std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
        })
        .manage(ThumbnailCancellationRegistry(std::sync::Mutex::new(
            std::collections::HashMap::new(),
        )))
        .manage(CameraDiscoveryService(
            shade_io::CameraDiscoveryService::new(),
        ))
        .manage(CameraThumbnailService(
            shade_io::CameraThumbnailService::new(),
        ))
        .setup(|app| {
            #[cfg(target_os = "windows")]
            if let Some(window) = app.get_webview_window("main") {
                window.set_decorations(false)?;
            }
            paths::init_app_paths(&app.handle().clone())?;
            let coordination_channel =
                app.state::<CoordinationChannelService>().0.clone();
            app.manage(ThumbnailProgressService(
                thumbnail_progress::ThumbnailProgress::new(coordination_channel),
            ));
            tauri::async_runtime::block_on(remote_control::start(
                app.handle().clone(),
                app.state::<remote_control::RemoteControlState>().0.clone(),
            ))?;
            tauri::async_runtime::block_on(db::setup_library_db())
                .map_err(|e| e.to_string())?;
            let library_index_db =
                tauri::async_runtime::block_on(db::setup_library_index_db())
                    .map_err(|e| e.to_string())?;
            let handle_progress = app.handle().clone();
            let handle_complete = app.handle().clone();
            app.manage(LibraryScanService(shade_io::LibraryScanService::new(
                library_index_db.clone(),
                move |library_id: &str, scanned: u64, total: u64| {
                    channel_server::channel_from_app(&handle_progress).send_blocking(
                        ChannelMessage::LibraryScanProgress {
                            library_id: library_id.to_owned(),
                            scanned,
                            total,
                        },
                    );
                },
                move |library_id: &str| {
                    channel_server::channel_from_app(&handle_complete).send_blocking(
                        ChannelMessage::LibraryScanComplete {
                            library_id: library_id.to_owned(),
                        },
                    );
                },
            )));
            let handle_s3_progress = app.handle().clone();
            let handle_s3_complete = app.handle().clone();
            app.manage(S3LibraryScanService(shade_io::S3LibraryScanService::new(
                library_index_db,
                move |library_id: &str, scanned: u64, total: u64| {
                    channel_server::channel_from_app(&handle_s3_progress).send_blocking(
                        ChannelMessage::LibraryScanProgress {
                            library_id: library_id.to_owned(),
                            scanned,
                            total,
                        },
                    );
                },
                move |library_id: &str| {
                    channel_server::channel_from_app(&handle_s3_complete).send_blocking(
                        ChannelMessage::LibraryScanComplete {
                            library_id: library_id.to_owned(),
                        },
                    );
                },
            )));
            let thumbnail_cache = std::sync::Arc::new(
                tauri::async_runtime::block_on(db::open_thumbnail_cache_db())
                    .map_err(|e| e.to_string())?,
            );
            app.manage(ThumbnailCacheDb(thumbnail_cache.clone()));
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            app.manage(tagging_worker::spawn_thumbnail_tagging_worker()?);
            let pairing_lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
            app.manage(PeerPairingState(pairing_lock.clone()));
            let handle = app.handle().clone();
            let secret_key = config::load_p2p_secret_key()?;
            let awareness = std::sync::Arc::new(tokio::sync::Mutex::new(
                shade_io::p2p::AwarenessState::default(),
            ));
            app.manage(AwarenessStateHandle(awareness.clone()));
            let p2p = std::sync::Arc::new(
                tauri::async_runtime::block_on(shade_io::p2p::LocalPeerDiscovery::bind(
                    secret_key,
                    std::sync::Arc::new(peers::AppPeerProvider::new(
                        handle,
                        awareness,
                        pairing_lock,
                    )),
                ))
                .map_err(|error| error.to_string())?,
            );
            config::save_p2p_secret_key(p2p.secret_key_bytes())?;
            tauri::async_runtime::block_on(async {
                *app.state::<P2pState>().0.write().await = Some(p2p);
            });
            camera_discovery::spawn_camera_discovery(app.handle().clone());
            s3_scan::prime_missing_library_indexes(&app.handle().clone())?;
            app.manage(LibrarySyncSchedulerService(
                sync::spawn_library_sync_scheduler(app.handle().clone()),
            ));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_image::open_image,
            open_image::open_image_encoded_bytes,
            open_image::open_image_bytes,
            open_image::export_image,
            dispatch::dispatch_mutation,
            dispatch::dispatch_read,
            peers::get_peer_image_bytes,
            peers::open_peer_image,
            masks::get_mask_thumbnail,
            remote_control::submit_remote_control_response,
            remote_control::get_remote_control_server_info,
            channel_server::register_coordination_channel,
            preview_channel::register_preview_channel,
            preview_scheduler::update_preview_viewports,
            promise_drag::start_tile_drag,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tauri application");
}
