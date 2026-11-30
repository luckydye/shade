//! Remote control: an MCP-style JSON-RPC server (one JSON message per line
//! over TCP on 127.0.0.1) that lets agents drive the app. Its address is
//! published in a discovery file ([`SERVER_INFO_FILE`]).
//!
//! The server is host-independent: tool calls go to a [`RemoteControlHandler`]
//! the host provides. Document tools are implemented here on [`App`]
//! ([`App::call_document_tool`]); tools acting on UI state (view, selection,
//! viewport) are parsed into a [`UiRequest`] the host answers.

use crate::editor::{
    adjustment_values, CreateBrushMaskParams, DeleteLayerParams, EditParams, GradientKind,
    GradientMaskParams, LayerOpacityParams, LayerVisibility, MoveLayerParams,
    RemoveMaskParams, RenameLayerParams, SetFrameParams, StampBrushMaskParams,
};
use crate::native::app::App;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

pub const PROTOCOL_VERSION: &str = "2025-03-26";
pub const SERVER_INFO_FILE: &str = "remote-control-server.json";
pub const SERVER_NAME: &str = "shade-ui-control";
/// Application identifier the desktop discovery file lives under.
pub const APP_IDENTIFIER: &str = "com.tihav.shade";

pub type ToolFuture = Pin<Box<dyn Future<Output = crate::Result<Value>> + Send>>;

/// Executes one `tools/call`. Errors become MCP tool errors (`isError`).
pub trait RemoteControlHandler: Send + Sync + 'static {
    fn call_tool(&self, name: String, arguments: Value) -> ToolFuture;
}

#[derive(Serialize, Clone, Debug)]
pub struct RemoteControlServerInfo {
    pub protocol: String,
    pub transport: String,
    pub address: String,
    pub server_name: String,
    pub server_version: String,
    pub info_path: String,
}

/// Where desktop builds publish the discovery file: the platform app-config
/// directory of [`APP_IDENTIFIER`].
pub fn desktop_server_info_path() -> crate::Result<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        crate::native::paths::home_dir()?.join("Library/Application Support")
    } else if cfg!(target_os = "windows") {
        PathBuf::from(std::env::var("APPDATA").map_err(|_| "APPDATA is not set".to_string())?)
    } else {
        match std::env::var("XDG_CONFIG_HOME") {
            Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => crate::native::paths::home_dir()?.join(".config"),
        }
    };
    Ok(base.join(APP_IDENTIFIER).join(SERVER_INFO_FILE))
}

/// Bind on an ephemeral localhost port, write the discovery file to
/// `info_path` and serve connections on the current tokio runtime.
pub async fn start_remote_control_server(
    info_path: PathBuf,
    handler: Arc<dyn RemoteControlHandler>,
) -> crate::Result<RemoteControlServerInfo> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|error| format!("failed to bind remote control server: {error}"))?;
    let address = listener
        .local_addr()
        .map_err(|error| format!("failed to read remote control address: {error}"))?;
    let info = RemoteControlServerInfo {
        protocol: "mcp-like".to_string(),
        transport: "tcp+jsonl".to_string(),
        address: address.to_string(),
        server_name: SERVER_NAME.to_string(),
        server_version: env!("CARGO_PKG_VERSION").to_string(),
        info_path: info_path.display().to_string(),
    };
    let parent = info_path
        .parent()
        .ok_or_else(|| format!("invalid discovery file path: {}", info_path.display()))?;
    std::fs::create_dir_all(parent).map_err(crate::Error::from)?;
    let body = serde_json::to_vec_pretty(&info).map_err(crate::Error::from)?;
    std::fs::write(&info_path, body).map_err(crate::Error::from)?;
    tokio::spawn(accept_loop(listener, handler));
    Ok(info)
}

async fn accept_loop(listener: TcpListener, handler: Arc<dyn RemoteControlHandler>) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let handler = handler.clone();
                tokio::spawn(async move {
                    if let Err(error) = handle_connection(stream, handler).await {
                        log::warn!("remote control connection failed: {error}");
                    }
                });
            }
            Err(error) => {
                log::error!("remote control accept failed: {error}");
                return;
            }
        }
    }
}

async fn handle_connection(
    stream: TcpStream,
    handler: Arc<dyn RemoteControlHandler>,
) -> crate::Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await.map_err(crate::Error::from)? {
        if line.trim().is_empty() {
            continue;
        }
        let response = match handle_message(handler.as_ref(), &line).await {
            Ok(Some(response)) => response,
            Ok(None) => continue,
            Err(error) => jsonrpc_error(Value::Null, -32700, &error.to_string()),
        };
        let body = serde_json::to_vec(&response).map_err(crate::Error::from)?;
        writer.write_all(&body).await.map_err(crate::Error::from)?;
        writer.write_all(b"\n").await.map_err(crate::Error::from)?;
    }
    Ok(())
}

async fn handle_message(
    handler: &dyn RemoteControlHandler,
    line: &str,
) -> crate::Result<Option<Value>> {
    let request: Value = serde_json::from_str(line).map_err(crate::Error::from)?;
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .ok_or_else(|| "remote control request is missing method".to_string())?;
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    if method == "notifications/initialized" && id.is_null() {
        return Ok(None);
    }
    let response = match method {
        "initialize" => jsonrpc_result(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        ),
        "ping" | "shutdown" => jsonrpc_result(id, json!({})),
        "tools/list" => jsonrpc_result(id, json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let params = request
                .get("params")
                .and_then(Value::as_object)
                .ok_or_else(|| "tools/call params must be an object".to_string())?;
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "tools/call params.name must be a string".to_string())?;
            let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
            match handler.call_tool(name.to_string(), arguments).await {
                Ok(value) => jsonrpc_result(id, tool_call_result(value)),
                Err(error) => jsonrpc_result(id, tool_call_error(&error.to_string())),
            }
        }
        _ => jsonrpc_error(id, -32601, "method not found"),
    };
    Ok(Some(response))
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tool_call_result(value: Value) -> Value {
    let text = serde_json::to_string_pretty(&value).expect("a JSON value always serializes");
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": value,
    })
}

fn tool_call_error(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true,
    })
}

// ── Argument parsing ─────────────────────────────────────────────────────

pub type Args = Map<String, Value>;

/// Tool arguments as an object; a missing `arguments` reads as `{}`.
pub fn tool_args(tool: &str, arguments: Value) -> crate::Result<Args> {
    match arguments {
        Value::Null => Ok(Map::new()),
        Value::Object(args) => Ok(args),
        _ => Err(format!("{tool} arguments must be an object").into()),
    }
}

pub fn optional_string(args: &Args, key: &str) -> crate::Result<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if !value.trim().is_empty() => Ok(Some(value.clone())),
        Some(_) => Err(format!("{key} must be a non-empty string").into()),
    }
}

pub fn string(args: &Args, key: &str) -> crate::Result<String> {
    optional_string(args, key)?
        .ok_or_else(|| format!("{key} must be a non-empty string").into())
}

/// Argument `key`, a string naming a variant of `T` (its serde name).
pub fn variant<T: serde::de::DeserializeOwned>(args: &Args, key: &str) -> crate::Result<T> {
    let name = string(args, key)?;
    serde_json::from_value(Value::String(name.clone()))
        .map_err(|_| format!("{key} has no value {name:?}").into())
}

pub fn index(args: &Args, key: &str) -> crate::Result<usize> {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .ok_or_else(|| format!("{key} must be a non-negative integer").into())
}

pub fn optional_number(args: &Args, key: &str) -> crate::Result<Option<f64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|value| value.is_finite())
            .map(Some)
            .ok_or_else(|| format!("{key} must be a finite number").into()),
    }
}

pub fn number(args: &Args, key: &str) -> crate::Result<f64> {
    optional_number(args, key)?
        .ok_or_else(|| format!("{key} must be a finite number").into())
}

pub fn optional_boolean(args: &Args, key: &str) -> crate::Result<Option<bool>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("{key} must be a boolean").into()),
    }
}

/// The optional `mode`: `append` (true) adds an artboard, `replace` (false,
/// the default) replaces the selected one.
pub fn open_mode(args: &Args) -> crate::Result<bool> {
    match optional_string(args, "mode")?.as_deref() {
        None | Some("replace") => Ok(false),
        Some("append") => Ok(true),
        Some(_) => Err("mode must be replace or append".into()),
    }
}

/// An `open_library_image` / `open_image_path` call resolved to the media
/// locator to open. The host places the artboard, then opens `path`.
#[derive(Debug)]
pub struct OpenRequest {
    pub path: String,
    pub append: bool,
}

// ── UI tools ─────────────────────────────────────────────────────────────

/// A tool call that reads or changes host UI state. The host answers with
/// its app-state JSON (`get_app_state`).
#[derive(Debug)]
pub enum UiRequest {
    GetAppState,
    ShowView { editor: bool },
    /// `show_media`: also switch to the media view (`select_media_library`);
    /// `open_library_image` only selects.
    SelectMediaLibrary { library_id: String, show_media: bool },
    SelectLayer { layer_index: usize },
    SetViewport { center_x: Option<f64>, center_y: Option<f64>, zoom: Option<f64> },
    /// Image-space (`screen: false`) or screen-space delta.
    PanViewport { delta_x: f64, delta_y: f64, screen: bool },
    /// Place the next open of `path` (sent before an [`OpenRequest`] runs).
    PlaceOpen { path: String, append: bool },
}

impl UiRequest {
    /// The UI request of a UI tool, `None` for document tools.
    pub fn parse(name: &str, arguments: &Value) -> crate::Result<Option<Self>> {
        let args = tool_args(name, arguments.clone())?;
        Ok(Some(match name {
            "get_app_state" => Self::GetAppState,
            "show_view" => match string(&args, "view")?.as_str() {
                "media" => Self::ShowView { editor: false },
                "editor" => Self::ShowView { editor: true },
                view => return Err(format!("unsupported view: {view}").into()),
            },
            "select_media_library" => Self::SelectMediaLibrary {
                library_id: string(&args, "libraryId")?,
                show_media: true,
            },
            "select_layer" => Self::SelectLayer {
                layer_index: index(&args, "layerIndex")?,
            },
            "set_viewport" => Self::SetViewport {
                center_x: optional_number(&args, "centerX")?,
                center_y: optional_number(&args, "centerY")?,
                zoom: optional_number(&args, "zoom")?,
            },
            "pan_viewport" => Self::PanViewport {
                delta_x: number(&args, "deltaX")?,
                delta_y: number(&args, "deltaY")?,
                screen: match optional_string(&args, "unit")?.as_deref() {
                    None | Some("image") => false,
                    Some("screen") => true,
                    Some(_) => return Err("unit must be image or screen".into()),
                },
            },
            _ => return Ok(None),
        }))
    }
}

// ── Document tools ───────────────────────────────────────────────────────

/// `apply_layer_edit` value keys per op, mapped to [`EditParams`] fields.
/// Keys missing from `values` keep the layer's current value.
pub fn edit_value_fields(op: &str) -> crate::Result<&'static [(&'static str, &'static str)]> {
    Ok(match op {
        "tone" => &[
            ("exposure", "exposure"),
            ("contrast", "contrast"),
            ("blacks", "blacks"),
            ("whites", "whites"),
            ("highlights", "highlights"),
            ("shadows", "shadows"),
            ("gamma", "gamma"),
        ],
        "color" => &[
            ("saturation", "saturation"),
            ("vibrancy", "vibrancy"),
            ("temperature", "temperature"),
            ("tint", "tint"),
            ("lift", "color_lift"),
            ("gamma", "color_gamma"),
            ("gain", "color_gain"),
        ],
        "curves" | "ls_curve" => &[("controlPoints", "curve_points")],
        "vignette" => &[("amount", "vignette_amount")],
        "sharpen" => &[("amount", "sharpen_amount")],
        "glow" => &[("amount", "glow_amount")],
        "grain" => &[("amount", "grain_amount"), ("size", "grain_size")],
        "hsl" => &[
            ("red_hue", "red_hue"),
            ("red_sat", "red_sat"),
            ("red_lum", "red_lum"),
            ("green_hue", "green_hue"),
            ("green_sat", "green_sat"),
            ("green_lum", "green_lum"),
            ("blue_hue", "blue_hue"),
            ("blue_sat", "blue_sat"),
            ("blue_lum", "blue_lum"),
        ],
        "denoise" => &[
            ("luma_strength", "denoise_luma_strength"),
            ("chroma_strength", "denoise_chroma_strength"),
            ("mode", "denoise_mode"),
        ],
        _ => return Err(format!("unsupported layer edit op: {op}").into()),
    })
}

impl App {
    /// The open request of an open tool, `None` for other tools.
    pub async fn resolve_open_tool(
        &self,
        name: &str,
        arguments: &Value,
    ) -> crate::Result<Option<OpenRequest>> {
        let args = tool_args(name, arguments.clone())?;
        let path = match name {
            "open_image_path" => string(&args, "path")?,
            "open_library_image" => {
                let library_id = string(&args, "libraryId")?;
                let media_id = optional_string(&args, "mediaId")?;
                let path = optional_string(&args, "path")?;
                let file_name = optional_string(&args, "name")?;
                let fingerprint = optional_string(&args, "fingerprint")?;
                let items = self.list_library_images(&library_id).await?.items;
                let mut matches = items.into_iter().filter(|item| {
                    media_id.as_ref() == Some(&item.path)
                        || path.as_ref() == Some(&item.path)
                        || file_name.as_ref() == Some(&item.name)
                        || fingerprint.is_some() && fingerprint == item.fingerprint
                });
                let item = matches.next().ok_or("library item not found")?;
                if matches.next().is_some() {
                    return Err("library item selector is ambiguous".into());
                }
                item.path
            }
            _ => return Ok(None),
        };
        Ok(Some(OpenRequest {
            path,
            append: open_mode(&args)?,
        }))
    }

    /// Run a document tool against the open document / libraries.
    pub async fn call_document_tool(&self, name: &str, arguments: Value) -> crate::Result<Value> {
        let args = tool_args(name, arguments)?;
        match name {
            "list_media_libraries" => to_json(self.list_media_libraries().await?),
            "list_library_images" => {
                let library_id = string(&args, "libraryId")?;
                let listing = self.list_library_images(&library_id).await?;
                let items: Vec<Value> = listing
                    .items
                    .into_iter()
                    .map(|item| {
                        json!({
                            "id": item.path,
                            "kind": "local",
                            "name": item.name,
                            "path": item.path,
                            "peerId": null,
                            "fingerprint": item.fingerprint,
                            "modifiedAt": item.modified_at,
                            "metadata": item.metadata,
                        })
                    })
                    .collect();
                Ok(json!({
                    "libraryId": library_id,
                    "isComplete": listing.is_complete,
                    "items": items,
                }))
            }
            "add_layer" => {
                let kind = variant(&args, "kind")?;
                let position = args
                    .contains_key("position")
                    .then(|| index(&args, "position"))
                    .transpose()?;
                let layer_index = self
                    .edit(|st| {
                        let added = st.add_layer(kind)?;
                        if let Some(position) = position {
                            st.move_layer(MoveLayerParams {
                                layer: added,
                                to: position,
                            })?;
                        }
                        Ok(st.doc.layer_index(added).expect("the added layer exists"))
                    })
                    .await?;
                self.layer_result(layer_index)
            }
            "delete_layer" => {
                let layer_idx = index(&args, "layerIndex")?;
                let layer = self.layer_at(layer_idx)?;
                self.edit(|st| {
                    if layer_kind(st, layer_idx)?.is_base_image() {
                        return Err("cannot delete the base image layer".into());
                    }
                    st.delete_layer(DeleteLayerParams { layer })
                })
                .await?;
                Ok(json!({ "layerCount": self.editor().doc.stack().layers().len() }))
            }
            "move_layer" => {
                let params = MoveLayerParams {
                    layer: self.layer_at(index(&args, "fromIndex")?)?,
                    to: index(&args, "toIndex")?,
                };
                self.edit(|st| st.move_layer(params)).await?;
                Ok(json!({ "layers": self.editor().layer_stack_info().layers }))
            }
            "set_layer_visible" => {
                let layer_idx = index(&args, "layerIndex")?;
                let layer = self.layer_at(layer_idx)?;
                let visible = optional_boolean(&args, "visible")?
                    .ok_or("visible must be a boolean")?;
                self.edit(|st| st.set_layer_visible(LayerVisibility { layer, visible }))
                    .await?;
                self.layer_result(layer_idx)
            }
            "set_layer_opacity" => {
                let layer_idx = index(&args, "layerIndex")?;
                let layer = self.layer_at(layer_idx)?;
                let opacity = number(&args, "opacity")? as f32;
                self.edit(|st| st.set_layer_opacity(LayerOpacityParams { layer, opacity }))
                    .await?;
                self.layer_result(layer_idx)
            }
            "rename_layer" => {
                let layer_idx = index(&args, "layerIndex")?;
                let layer = self.layer_at(layer_idx)?;
                let name = optional_string(&args, "name")?;
                self.edit(|st| st.rename_layer(RenameLayerParams { layer, name }))
                    .await?;
                self.layer_result(layer_idx)
            }
            "apply_layer_edit" => {
                let layer_idx = index(&args, "layerIndex")?;
                let layer = self.layer_at(layer_idx)?;
                let op = string(&args, "op")?;
                let values = match args.get("values") {
                    Some(Value::Object(values)) => values.clone(),
                    _ => return Err("values must be an object".into()),
                };
                let fields = edit_value_fields(&op)?;
                if let Some(unknown) = values
                    .keys()
                    .find(|key| !fields.iter().any(|(input, _)| input == key))
                {
                    return Err(format!("unknown {op} value: {unknown}").into());
                }
                self.edit(|st| {
                    let shade_lib::Layer::Adjustment { ops } = layer_kind(st, layer_idx)? else {
                        return Err("target layer must be an adjustment layer".into());
                    };
                    let current = to_json(adjustment_values(ops))?;
                    let mut params = Map::new();
                    params.insert("layer".into(), json!(layer));
                    params.insert("op".into(), json!(op));
                    for (input, field) in fields {
                        let current_value = current
                            .get(op.as_str())
                            .and_then(|group| group.get(*input));
                        if let Some(value) = values.get(*input).or(current_value) {
                            params.insert((*field).into(), value.clone());
                        }
                    }
                    let params: EditParams = serde_json::from_value(Value::Object(params))
                        .map_err(|e| format!("apply_layer_edit: invalid values: {e}"))?;
                    st.apply_edit(params)
                })
                .await?;
                self.layer_result(layer_idx)
            }
            "set_frame" | "set_crop_rect" => {
                let frame = self.edit(|st| {
                    let current = st.doc.stack().frame().unwrap_or(shade_lib::Frame {
                        x: 0.0,
                        y: 0.0,
                        width: st.doc.width() as f32,
                        height: st.doc.height() as f32,
                    });
                    let value = |key, current: f32| {
                        optional_number(&args, key).map(|v| v.map_or(current, |v| v as f32))
                    };
                    st.set_frame(SetFrameParams {
                        x: value("x", current.x)?,
                        y: value("y", current.y)?,
                        width: value("width", current.width)?,
                        height: value("height", current.height)?,
                    })?;
                    Ok(st.layer_stack_info().frame)
                })
                .await?;
                Ok(json!({ "frame": frame }))
            }
            "set_layer_mask" => {
                let layer_idx = index(&args, "layerIndex")?;
                let layer = self.layer_at(layer_idx)?;
                let kind = string(&args, "kind")?;
                let coordinate = |key| number(&args, key).map(|v| Some(v as f32));
                let gradient = match kind.as_str() {
                    "linear" => Some(GradientMaskParams {
                        layer,
                        kind: GradientKind::Linear,
                        x1: coordinate("x1")?,
                        y1: coordinate("y1")?,
                        x2: coordinate("x2")?,
                        y2: coordinate("y2")?,
                        cx: None,
                        cy: None,
                        radius: None,
                    }),
                    "radial" => Some(GradientMaskParams {
                        layer,
                        kind: GradientKind::Radial,
                        x1: None,
                        y1: None,
                        x2: None,
                        y2: None,
                        cx: coordinate("cx")?,
                        cy: coordinate("cy")?,
                        radius: coordinate("radius")?,
                    }),
                    "remove" | "brush" => None,
                    _ => return Err(format!("unsupported mask kind: {kind}").into()),
                };
                self.edit(|st| {
                    require_adjustment_layer(st, layer_idx)?;
                    match gradient {
                        Some(params) => st.apply_gradient_mask(params),
                        None if kind == "remove" => {
                            st.remove_mask(RemoveMaskParams { layer })
                        }
                        None => st.create_brush_mask(CreateBrushMaskParams { layer }),
                    }
                })
                .await?;
                self.mask_result(layer_idx)
            }
            "paint_brush_mask" => {
                let layer_idx = index(&args, "layerIndex")?;
                let layer = self.layer_at(layer_idx)?;
                let params = StampBrushMaskParams {
                    layer,
                    cx: number(&args, "cx")? as f32,
                    cy: number(&args, "cy")? as f32,
                    radius: number(&args, "radius")? as f32,
                    softness: number(&args, "softness")? as f32,
                    erase: optional_boolean(&args, "erase")?.unwrap_or(false),
                };
                self.edit(|st| {
                    require_adjustment_layer(st, layer_idx)?;
                    let mask = st.entry(layer)?.mask;
                    let is_brush = mask
                        .and_then(|id| st.doc.stack().mask_params().get(&id))
                        .is_some_and(|params| matches!(params, shade_lib::MaskParams::Brush { .. }));
                    if !is_brush {
                        return Err("target layer does not have a brush mask".into());
                    }
                    st.stamp_brush_mask(params)
                })
                .await?;
                self.mask_result(layer_idx)
            }
            _ => Err(format!("unknown remote control tool: {name}").into()),
        }
    }

    /// The id of the layer at `layer_index`: the tool API addresses layers by
    /// index, the editor by id.
    pub fn layer_at(&self, layer_index: usize) -> crate::Result<shade_lib::LayerId> {
        self.editor()
            .doc
            .layer_id(layer_index)
            .ok_or_else(|| "layer index is out of bounds".into())
    }

    pub fn layer_result(&self, layer_index: usize) -> crate::Result<Value> {
        let mut layers = self.editor().layer_stack_info().layers;
        if layer_index >= layers.len() {
            return Err("layer index is out of bounds".into());
        }
        Ok(json!({ "layerIndex": layer_index, "layer": layers.swap_remove(layer_index) }))
    }

    pub fn mask_result(&self, layer_index: usize) -> crate::Result<Value> {
        let mut layers = self.editor().layer_stack_info().layers;
        if layer_index >= layers.len() {
            return Err("layer index is out of bounds".into());
        }
        Ok(json!({
            "layerIndex": layer_index,
            "mask": layers.swap_remove(layer_index).mask_params,
        }))
    }
}

pub fn layer_kind(
    st: &crate::editor::EditorState,
    layer_idx: usize,
) -> crate::Result<&shade_lib::Layer> {
    st.doc.stack()
        .layers()
        .get(layer_idx)
        .map(|entry| &entry.layer)
        .ok_or_else(|| "layer index is out of bounds".into())
}

pub fn require_adjustment_layer(
    st: &crate::editor::EditorState,
    layer_idx: usize,
) -> crate::Result<()> {
    match layer_kind(st, layer_idx)? {
        shade_lib::Layer::Adjustment { .. } => Ok(()),
        _ => Err("target layer must be an adjustment layer".into()),
    }
}

pub fn to_json(value: impl Serialize) -> crate::Result<Value> {
    serde_json::to_value(value).map_err(crate::Error::from)
}

pub fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({ "name": name, "description": description, "inputSchema": input_schema })
}

pub fn tool_definitions() -> Vec<Value> {
    let layer_index = || json!({ "type": "integer", "minimum": 0 });
    let no_args = || json!({ "type": "object", "properties": {}, "additionalProperties": false });
    let open_mode = || json!({ "type": "string", "enum": ["replace", "append"] });
    vec![
        tool("get_app_state", "Return current UI, artboard, and layer state.", no_args()),
        tool(
            "show_view",
            "Navigate to media or editor view.",
            json!({
                "type": "object",
                "properties": { "view": { "type": "string", "enum": ["media", "editor"] } },
                "required": ["view"],
                "additionalProperties": false,
            }),
        ),
        tool("list_media_libraries", "List available media libraries.", no_args()),
        tool(
            "select_media_library",
            "Select library in media browser.",
            json!({
                "type": "object",
                "properties": { "libraryId": { "type": "string" } },
                "required": ["libraryId"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "list_library_images",
            "List items inside one media library.",
            json!({
                "type": "object",
                "properties": { "libraryId": { "type": "string" } },
                "required": ["libraryId"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "open_library_image",
            "Open one image from library by id, path, name, or fingerprint.",
            json!({
                "type": "object",
                "properties": {
                    "libraryId": { "type": "string" },
                    "mediaId": { "type": "string" },
                    "path": { "type": "string" },
                    "name": { "type": "string" },
                    "fingerprint": { "type": "string" },
                    "mode": open_mode(),
                },
                "required": ["libraryId"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "open_image_path",
            "Open one local image path directly.",
            json!({
                "type": "object",
                "properties": { "path": { "type": "string" }, "mode": open_mode() },
                "required": ["path"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "select_layer",
            "Select one layer by index.",
            json!({
                "type": "object",
                "properties": { "layerIndex": layer_index() },
                "required": ["layerIndex"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "add_layer",
            "Add adjustment, curves, or ls_curve layer.",
            json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["adjustment", "curves", "ls_curve"] },
                    "position": layer_index(),
                },
                "required": ["kind"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "delete_layer",
            "Delete one non-image layer by index.",
            json!({
                "type": "object",
                "properties": { "layerIndex": layer_index() },
                "required": ["layerIndex"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "move_layer",
            "Reorder one layer.",
            json!({
                "type": "object",
                "properties": { "fromIndex": layer_index(), "toIndex": layer_index() },
                "required": ["fromIndex", "toIndex"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "set_layer_visible",
            "Change layer visibility.",
            json!({
                "type": "object",
                "properties": { "layerIndex": layer_index(), "visible": { "type": "boolean" } },
                "required": ["layerIndex", "visible"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "set_layer_opacity",
            "Change layer opacity.",
            json!({
                "type": "object",
                "properties": { "layerIndex": layer_index(), "opacity": { "type": "number" } },
                "required": ["layerIndex", "opacity"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "rename_layer",
            "Rename one layer.",
            json!({
                "type": "object",
                "properties": {
                    "layerIndex": layer_index(),
                    "name": { "type": ["string", "null"] },
                },
                "required": ["layerIndex"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "apply_layer_edit",
            "Apply adjustment values to one layer.",
            json!({
                "type": "object",
                "properties": {
                    "layerIndex": layer_index(),
                    "op": {
                        "type": "string",
                        "enum": [
                            "tone", "color", "curves", "ls_curve", "vignette",
                            "sharpen", "grain", "glow", "hsl", "denoise"
                        ]
                    },
                    "values": { "type": "object" },
                },
                "required": ["layerIndex", "op", "values"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "set_frame",
            "Set the document output frame (crop / canvas bounds) in source-image pixels.",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width": { "type": "number" },
                    "height": { "type": "number" },
                },
                "additionalProperties": false,
            }),
        ),
        tool(
            "set_layer_mask",
            "Create, replace, or remove mask on adjustment layer.",
            json!({
                "type": "object",
                "properties": {
                    "layerIndex": layer_index(),
                    "kind": { "type": "string", "enum": ["remove", "brush", "linear", "radial"] },
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "x2": { "type": "number" },
                    "y2": { "type": "number" },
                    "cx": { "type": "number" },
                    "cy": { "type": "number" },
                    "radius": { "type": "number" },
                },
                "required": ["layerIndex", "kind"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "set_viewport",
            "Set exact viewport center and zoom.",
            json!({
                "type": "object",
                "properties": {
                    "centerX": { "type": "number" },
                    "centerY": { "type": "number" },
                    "zoom": { "type": "number" },
                },
                "additionalProperties": false,
            }),
        ),
        tool(
            "pan_viewport",
            "Pan viewport by image-space or screen-space delta.",
            json!({
                "type": "object",
                "properties": {
                    "deltaX": { "type": "number" },
                    "deltaY": { "type": "number" },
                    "unit": { "type": "string", "enum": ["image", "screen"] },
                },
                "required": ["deltaX", "deltaY"],
                "additionalProperties": false,
            }),
        ),
        tool(
            "paint_brush_mask",
            "Stamp brush mask on adjustment layer.",
            json!({
                "type": "object",
                "properties": {
                    "layerIndex": layer_index(),
                    "cx": { "type": "number" },
                    "cy": { "type": "number" },
                    "radius": { "type": "number" },
                    "softness": { "type": "number" },
                    "erase": { "type": "boolean" },
                },
                "required": ["layerIndex", "cx", "cy", "radius", "softness"],
                "additionalProperties": false,
            }),
        ),
    ]
}
