//! Coordination channel server: stores the active frontend channel handle.
//!
//! Sends are synchronous and never panic if the frontend has reloaded — `send`
//! is a no-op when no channel is registered.

use std::sync::{Arc, RwLock};

use tauri::ipc::Channel;

use crate::channel_protocol::ChannelMessage;

#[derive(Default)]
pub struct CoordinationChannel {
    inner: RwLock<Option<Channel<ChannelMessage>>>,
}

impl CoordinationChannel {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn register(&self, channel: Channel<ChannelMessage>) {
        *self
            .inner
            .write()
            .expect("coordination channel lock poisoned") = Some(channel);
    }

    /// Fire-and-forget send. Failures (no channel registered, JS reloaded) are
    /// swallowed by design — coordination messages are not load-bearing.
    pub fn send(&self, msg: ChannelMessage) {
        if let Some(ch) = self
            .inner
            .read()
            .expect("coordination channel lock poisoned")
            .as_ref()
        {
            let _ = ch.send(msg);
        }
    }
}

pub struct CoordinationChannelService(pub Arc<CoordinationChannel>);

#[tauri::command]
pub async fn register_coordination_channel(
    channel: Channel<ChannelMessage>,
    service: tauri::State<'_, CoordinationChannelService>,
    app: tauri::State<'_, crate::AppState>,
) -> Result<(), String> {
    service.0.register(channel);
    // Immediately push the current layer stack so the frontend can populate
    // its store without a separate `get_layer_stack` invoke.
    app.0.broadcast_layer_stack();
    Ok(())
}
