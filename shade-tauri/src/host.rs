//! [`shade_app::AppHost`] for the Tauri shell: events go over the
//! coordination channel, frames over the preview channel, pairing prompts
//! through the dialog plugin.

use crate::channel_protocol::ChannelMessage;
use crate::channel_server::CoordinationChannel;
use crate::preview_channel::PreviewChannel;
use shade_app::{AppEvent, AppHost, PairingRequest, PreviewFrame};
use std::sync::Arc;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub struct TauriHost {
    pub app: tauri::AppHandle,
    pub coordination: Arc<CoordinationChannel>,
    pub preview: Arc<PreviewChannel>,
}

impl AppHost for TauriHost {
    fn emit(&self, event: AppEvent) {
        self.coordination.send(ChannelMessage::App(event));
    }

    fn preview_frame(&self, frame: PreviewFrame) {
        self.preview.send(frame);
    }

    fn confirm_peer_pairing(&self, request: PairingRequest) -> bool {
        let message = match request {
            PairingRequest::Outbound { peer_endpoint_id } => {
                format!("Pair peer {peer_endpoint_id} with this device?")
            }
            PairingRequest::Inbound { peer_endpoint_id } => format!(
                "Peer {peer_endpoint_id} wants to browse your media library.\nAllow and pair this peer on this device?"
            ),
        };
        self.app
            .dialog()
            .message(message)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Pair".into(),
                "Deny".into(),
            ))
            .blocking_show()
    }
}
