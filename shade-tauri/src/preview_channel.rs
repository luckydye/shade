//! Preview channel: dedicated `Channel<PreviewFrame>` for pushing pixel frames
//! from Rust to the frontend.
//!
//! Separate from the coordination channel so that frame size and volume cannot
//! affect coordination message latency. This is the only IPC path that carries
//! binary pixel data (other than the `shade://` custom protocol used for
//! thumbnails).

use std::sync::{Arc, RwLock};

use serde::Serialize;
use shade_app::{PreviewColorSpace, PreviewFrame, PreviewFrameKind, PreviewQuality};
use tauri::ipc::{Channel, InvokeResponseBody};

/// IPC wrapper for a core [`PreviewFrame`].
pub struct IpcPreviewFrame(pub PreviewFrame);

impl tauri::ipc::IpcResponse for IpcPreviewFrame {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        let frame = self.0;
        // Pack header JSON + raw pixel bytes into a single Response. The
        // frontend reads metadata from headers and the pixel buffer from the
        // body.
        #[derive(Serialize)]
        struct Header<'a> {
            artboard_id: &'a str,
            generation: u64,
            quality: PreviewQuality,
            width: u32,
            height: u32,
            crop_x: f64,
            crop_y: f64,
            crop_width: f64,
            crop_height: f64,
            kind: PreviewFrameKind,
            color_space: PreviewColorSpace,
        }
        let header = Header {
            artboard_id: &frame.artboard_id,
            generation: frame.generation,
            quality: frame.quality,
            width: frame.width,
            height: frame.height,
            crop_x: frame.crop_x,
            crop_y: frame.crop_y,
            crop_width: frame.crop_width,
            crop_height: frame.crop_height,
            kind: frame.kind,
            color_space: frame.color_space,
        };
        let header_json = serde_json::to_vec(&header)
            .map_err(|e| tauri::Error::Anyhow(anyhow::anyhow!(e)))?;
        let header_len = (header_json.len() as u32).to_le_bytes();
        let mut packed = Vec::with_capacity(4 + header_json.len() + frame.pixels.len());
        packed.extend_from_slice(&header_len);
        packed.extend_from_slice(&header_json);
        packed.extend_from_slice(&frame.pixels);
        Ok(InvokeResponseBody::Raw(packed))
    }
}

#[derive(Default)]
pub struct PreviewChannel {
    inner: RwLock<Option<Channel<IpcPreviewFrame>>>,
}

impl PreviewChannel {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn register(&self, channel: Channel<IpcPreviewFrame>) {
        *self.inner.write().expect("preview channel lock poisoned") = Some(channel);
    }

    pub fn send(&self, frame: PreviewFrame) {
        if let Some(ch) = self
            .inner
            .read()
            .expect("preview channel lock poisoned")
            .as_ref()
        {
            let _ = ch.send(IpcPreviewFrame(frame));
        }
    }
}

pub struct PreviewChannelService(pub Arc<PreviewChannel>);

#[tauri::command]
pub async fn register_preview_channel(
    channel: Channel<IpcPreviewFrame>,
    service: tauri::State<'_, PreviewChannelService>,
) -> Result<(), String> {
    service.0.register(channel);
    Ok(())
}
