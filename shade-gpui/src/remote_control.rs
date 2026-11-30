//! In-process remote control. Document tools run on the core's ordered job
//! queue, so they serialize with the UI's own edits; UI tools travel as
//! [`HostMessage::RemoteUi`] to the store, in order with core events.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::Context;
use serde_json::{json, Value};
use shade_app::remote_control::{
    start_remote_control_server, OpenRequest, RemoteControlHandler, ToolFuture, UiRequest,
};
use crate::canvas_math::controls::pan_camera_by_screen_delta;
use crate::canvas_math::view::viewport_zoom_percent;

use crate::canvas::OpenMode;
use crate::core::{Core, HostMessage};
use crate::store::{Store, View};

pub struct RemoteTools {
    pub core: Arc<Core>,
}

/// Serve remote control for `core`, publishing the discovery file at `info_path`.
pub fn start(core: &Arc<Core>, info_path: PathBuf) {
    let handler = Arc::new(RemoteTools { core: core.clone() });
    core.runtime
        .block_on(start_remote_control_server(info_path, handler))
        .expect("failed to start the remote control server");
}

impl RemoteControlHandler for RemoteTools {
    fn call_tool(&self, name: String, arguments: Value) -> ToolFuture {
        let core = self.core.clone();
        Box::pin(async move {
            if let Some(request) = UiRequest::parse(&name, &arguments)? {
                return ask_ui(&core, request).await;
            }
            if name == "open_library_image" {
                let library_id = arguments
                    .get("libraryId")
                    .and_then(Value::as_str)
                    .ok_or("libraryId must be a non-empty string")?
                    .to_string();
                ask_ui(
                    &core,
                    UiRequest::SelectMediaLibrary {
                        library_id,
                        show_media: false,
                    },
                )
                .await?;
            }
            let open = core
                .run_ordered({
                    let (name, arguments) = (name.clone(), arguments.clone());
                    move |app| async move { app.resolve_open_tool(&name, &arguments).await }
                })
                .await?;
            if let Some(OpenRequest { path, append }) = open {
                ask_ui(
                    &core,
                    UiRequest::PlaceOpen {
                        path: path.clone(),
                        append,
                    },
                )
                .await?;
                let opened = path.clone();
                core.run_ordered(move |app| async move { app.open_image(&opened).await })
                    .await?;
                return Ok(json!({ "opened": path }));
            }
            core.run_ordered(move |app| async move {
                app.call_document_tool(&name, arguments).await
            })
            .await
        })
    }
}

pub async fn ask_ui(core: &Core, request: UiRequest) -> shade_app::Result<Value> {
    let (reply, answer) = futures::channel::oneshot::channel();
    core.bridge.send(HostMessage::RemoteUi { request, reply });
    answer.await.map_err(|_| "the UI is gone".to_string())?
}

impl Store {
    /// Apply a remote-control UI request; answers with the app state.
    pub fn handle_remote_ui(
        &mut self,
        request: UiRequest,
        cx: &mut Context<Self>,
    ) -> shade_app::Result<Value> {
        match request {
            UiRequest::GetAppState => {}
            UiRequest::ShowView { editor: true } => {
                if self.document.is_none() {
                    return Err("no image is open".into());
                }
                self.show_editor(cx);
            }
            UiRequest::ShowView { editor: false } => self.show_library(cx),
            UiRequest::SelectMediaLibrary {
                library_id,
                show_media,
            } => {
                if !self
                    .libraries
                    .iter()
                    .any(|library| library.id == library_id)
                {
                    return Err(format!("unknown media library: {library_id}").into());
                }
                if self.active_library.as_ref() != Some(&library_id) {
                    self.select_library(library_id, cx);
                }
                if show_media {
                    self.show_library(cx);
                }
            }
            UiRequest::SelectLayer { layer_index } => {
                let count = self.stack.as_ref().map_or(0, |stack| stack.layers.len());
                if layer_index >= count {
                    return Err("layer index is out of bounds".into());
                }
                self.select_layer(self.layer_id_at(layer_index), cx);
            }
            UiRequest::SetViewport {
                center_x,
                center_y,
                zoom,
            } => {
                if self.document.is_none() {
                    return Err("cannot set viewport without a loaded image".into());
                }
                if zoom.is_some_and(|zoom| zoom <= 0.0) {
                    return Err("viewport zoom must be positive".into());
                }
                let camera = &mut self.viewport.camera;
                camera.center_x = center_x.unwrap_or(camera.center_x);
                camera.center_y = center_y.unwrap_or(camera.center_y);
                camera.zoom = zoom.unwrap_or(camera.zoom);
                self.request_preview();
            }
            UiRequest::PanViewport {
                delta_x,
                delta_y,
                screen,
            } => {
                let fit = self.fit().ok_or("cannot pan without a loaded image")?;
                let camera = &mut self.viewport.camera;
                if screen {
                    // Content follows the delta, like dragging the canvas.
                    *camera = pan_camera_by_screen_delta(
                        *camera,
                        self.viewport.screen,
                        fit,
                        -delta_x,
                        -delta_y,
                    );
                } else {
                    camera.center_x += delta_x;
                    camera.center_y += delta_y;
                }
                self.request_preview();
            }
            UiRequest::PlaceOpen { path, append } => {
                let mode = if append {
                    OpenMode::Append
                } else {
                    OpenMode::Replace
                };
                self.canvas.open_modes.insert(path, mode);
            }
        }
        cx.notify();
        Ok(self.remote_app_state())
    }

    /// `get_app_state` payload (shape of the Solid UI's `appStateSnapshot`).
    pub fn remote_app_state(&self) -> Value {
        let viewport = self.viewport;
        let camera = viewport.camera;
        let fit = self.fit();
        let local_fit = self.local_fit();
        let document = self.document.as_ref();
        json!({
            "currentView": match self.view {
                View::Library => "media",
                View::Editor => "editor",
            },
            "selectedLibraryId": self.active_library,
            "sourceName": document.and_then(|doc| doc.source_name.clone()),
            "selectedLayerIdx": self.selected_index().map_or(-1, |idx| idx as i64),
            "layers": self.stack.as_ref().map(|stack| &stack.layers),
            "frame": self.stack.as_ref().and_then(|stack| stack.frame.as_ref()),
            "canUndo": self.stack.as_ref().is_some_and(|stack| stack.can_undo),
            "canRedo": self.stack.as_ref().is_some_and(|stack| stack.can_redo),
            "canvasWidth": document.map_or(0, |doc| doc.info.canvas_width),
            "canvasHeight": document.map_or(0, |doc| doc.info.canvas_height),
            "sourceBitDepth": document.map(|doc| doc.info.source_bit_depth.clone()),
            "viewport": {
                "zoom": camera.zoom,
                "centerX": camera.center_x,
                "centerY": camera.center_y,
                "screenWidth": viewport.screen.width,
                "screenHeight": viewport.screen.height,
                "zoomPercent": local_fit.and_then(|fit| viewport_zoom_percent(viewport.screen, fit, camera.zoom)),
                "fitX": fit.map(|fit| fit.x),
                "fitY": fit.map(|fit| fit.y),
                "fitWidth": fit.map(|fit| fit.width),
                "fitHeight": fit.map(|fit| fit.height),
            },
            "isLoading": self.opening,
        })
    }
}
