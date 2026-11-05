//! Tauri host of the shade-app remote-control server: every tool call is
//! forwarded to the Solid UI (`remote-control-request` event), which answers
//! through `submit_remote_control_response`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use shade_app::remote_control::{
    desktop_server_info_path, start_remote_control_server, RemoteControlHandler,
    RemoteControlServerInfo, ToolFuture,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Emitter, Runtime};
use tokio::sync::oneshot;

const REQUEST_EVENT: &str = "remote-control-request";
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

pub struct RemoteControlState(pub Arc<RemoteControlShared>);

impl Default for RemoteControlState {
    fn default() -> Self {
        Self(Arc::new(RemoteControlShared::default()))
    }
}

#[derive(Default)]
pub struct RemoteControlShared {
    pending: Mutex<HashMap<String, oneshot::Sender<UiToolResponse>>>,
    info: Mutex<Option<RemoteControlServerInfo>>,
}

impl RemoteControlShared {
    fn pending(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<UiToolResponse>>>, String>
    {
        self.pending
            .lock()
            .map_err(|_| "remote control state lock poisoned".to_string())
    }
}

#[derive(Serialize, Clone)]
struct UiToolRequest {
    request_id: String,
    tool_name: String,
    arguments: Value,
}

struct UiToolResponse {
    result: Option<Value>,
    error: Option<String>,
}

#[derive(Deserialize)]
pub struct SubmitRemoteControlResponseParams {
    pub request_id: String,
    pub result: Option<Value>,
    pub error: Option<String>,
}

#[tauri::command]
pub fn submit_remote_control_response(
    params: SubmitRemoteControlResponseParams,
    state: tauri::State<'_, RemoteControlState>,
) -> Result<(), String> {
    let sender = state
        .0
        .pending()?
        .remove(&params.request_id)
        .ok_or_else(|| format!("unknown remote control request: {}", params.request_id))?;
    sender
        .send(UiToolResponse {
            result: params.result,
            error: params.error,
        })
        .map_err(|_| "remote control response channel is closed".to_string())
}

#[tauri::command]
pub fn get_remote_control_server_info(
    state: tauri::State<'_, RemoteControlState>,
) -> Result<RemoteControlServerInfo, String> {
    state
        .0
        .info
        .lock()
        .map_err(|_| "remote control state lock poisoned".to_string())?
        .clone()
        .ok_or_else(|| "remote control server is not initialized".to_string())
}

pub async fn start<R: Runtime>(
    app: tauri::AppHandle<R>,
    shared: Arc<RemoteControlShared>,
) -> Result<(), String> {
    let handler = Arc::new(UiForwarder {
        app,
        shared: shared.clone(),
    });
    let info = start_remote_control_server(desktop_server_info_path()?, handler).await?;
    *shared
        .info
        .lock()
        .map_err(|_| "remote control state lock poisoned".to_string())? = Some(info);
    Ok(())
}

pub struct UiForwarder<R: Runtime> {
    app: tauri::AppHandle<R>,
    shared: Arc<RemoteControlShared>,
}

impl<R: Runtime> RemoteControlHandler for UiForwarder<R> {
    fn call_tool(&self, tool_name: String, arguments: Value) -> ToolFuture {
        let app = self.app.clone();
        let shared = self.shared.clone();
        Box::pin(async move {
            let request_id = uuid::Uuid::new_v4().to_string();
            let (tx, rx) = oneshot::channel();
            shared.pending()?.insert(request_id.clone(), tx);
            let request = UiToolRequest {
                request_id: request_id.clone(),
                tool_name,
                arguments,
            };
            let failure = match app.emit(REQUEST_EVENT, request) {
                Err(error) => error.to_string(),
                Ok(()) => match tokio::time::timeout(RESPONSE_TIMEOUT, rx).await {
                    Ok(Ok(response)) => {
                        return match response.error {
                            Some(error) => Err(error),
                            None => Ok(response.result.unwrap_or(Value::Null)),
                        }
                    }
                    Ok(Err(_)) => "remote control UI disconnected".to_string(),
                    Err(_) => "remote control UI timed out".to_string(),
                },
            };
            shared.pending()?.remove(&request_id);
            Err(failure)
        })
    }
}
