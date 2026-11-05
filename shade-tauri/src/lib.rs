mod channel_protocol;
mod channel_server;
mod dispatch;
mod host;
mod preview_channel;
mod promise_drag;
mod remote_control;
mod shade_uri;

pub use channel_protocol::ChannelMessage;
pub use channel_server::{CoordinationChannel, CoordinationChannelService};
pub use preview_channel::{PreviewChannel, PreviewChannelService};

use std::sync::Arc;
use tauri::Manager;

/// The application core, created during setup.
pub struct AppState(pub Arc<shade_app::App>);
pub type ThumbnailCancellationMap =
    std::collections::HashMap<String, tokio::sync::oneshot::Sender<()>>;
pub struct ThumbnailCancellationRegistry(pub std::sync::Mutex<ThumbnailCancellationMap>);

pub fn run() {
    tauri::Builder::default()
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
        .manage(remote_control::RemoteControlState::default())
        .manage(ThumbnailCancellationRegistry(std::sync::Mutex::new(
            std::collections::HashMap::new(),
        )))
        .setup(|app| {
            #[cfg(target_os = "windows")]
            if let Some(window) = app.get_webview_window("main") {
                window.set_decorations(false)?;
            }
            tauri::async_runtime::block_on(remote_control::start(
                app.handle().clone(),
                app.state::<remote_control::RemoteControlState>().0.clone(),
            ))?;
            let host = Arc::new(host::TauriHost {
                app: app.handle().clone(),
                coordination: app.state::<CoordinationChannelService>().0.clone(),
                preview: app.state::<PreviewChannelService>().0.clone(),
            });
            let core = tauri::async_runtime::block_on(shade_app::App::start(
                host,
                shade_app::AppPaths::desktop()?,
            ))?;
            app.manage(AppState(core));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            dispatch::open_image,
            dispatch::open_image_encoded_bytes,
            dispatch::open_image_bytes,
            dispatch::export_image,
            dispatch::dispatch_mutation,
            dispatch::dispatch_read,
            dispatch::get_peer_image_bytes,
            dispatch::open_peer_image,
            dispatch::get_mask_thumbnail,
            remote_control::submit_remote_control_response,
            remote_control::get_remote_control_server_info,
            channel_server::register_coordination_channel,
            preview_channel::register_preview_channel,
            dispatch::update_preview_viewports,
            promise_drag::start_tile_drag,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tauri application");
}
