//! Web host of the shared editor core: a [`shade_app::editor::EditorState`]
//! driven through JSON mutations from the web worker, the GPU renderer, and
//! the pure `shade-canvas` math the main-thread UI calls directly.

use js_sys::{Object, Reflect, Uint8Array};
use serde::Deserialize;
use shade_app::editor::*;
use shade_canvas::crop::{self, CropAspectRatioPreset, FrameResizeHandle};
use shade_canvas::curve::{self, ControlPoint, CurveRange};
use shade_canvas::types::FrameRect;
use shade_io::{fingerprint_from_bytes, load_image_bytes_f32_with_info};
use shade_lib::{PreviewCrop, Renderer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

thread_local! {
    static EDITOR: RefCell<EditorState> = RefCell::new(EditorState::default());
    static RENDERER: RefCell<Option<Rc<Renderer>>> = const { RefCell::new(None) };
}

#[wasm_bindgen(start)]
pub fn init() {
    console_error_panic_hook::set_once();
}

fn js_err(error: impl ToString) -> JsValue {
    JsValue::from_str(&error.to_string())
}

fn to_js<T: serde::Serialize>(value: &T) -> Result<JsValue, JsValue> {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(js_err)
}

fn from_js<T: serde::de::DeserializeOwned>(value: JsValue) -> Result<T, JsValue> {
    serde_wasm_bindgen::from_value(value).map_err(js_err)
}

/// Editor mutations sent by the web worker (`MutationRequest` in shade-web).
/// Persisted-document payloads travel as JSON strings: their maps are keyed
/// by integer ids, which serde cannot read back through an internally tagged
/// enum.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Mutation {
    AddLayer {
        kind: String,
    },
    DeleteLayer(DeleteLayerParams),
    MoveLayer(MoveLayerParams),
    StepLayer(StepLayerParams),
    GroupLayer(GroupLayerParams),
    Ungroup(UngroupParams),
    SetGroupCollapsed(GroupCollapsedParams),
    SetLayerVisible(LayerVisibility),
    SetLayerOpacity(LayerOpacityParams),
    RenameLayer(RenameLayerParams),
    ReplaceStack {
        layers_json: String,
    },
    ApplyEdit(EditParams),
    ApplyGradientMask(GradientMaskParams),
    RemoveMask(RemoveMaskParams),
    SetMaskInverted(SetMaskInvertedParams),
    CreateBrushMask(CreateBrushMaskParams),
    StampBrushMask(StampBrushMaskParams),
    AddTextLayer(AddTextLayerParams),
    UpdateTextContent(UpdateTextContentParams),
    UpdateTextStyle(UpdateTextStyleParams),
    SetTextTransform(SetTextTransformParams),
    SetImageTransform(SetImageTransformParams),
    SetFrame(SetFrameParams),
    SetArtboardBackground(SetArtboardBackgroundParams),
    AddFont(AddFontParams),
    PruneUnusedFonts,
    /// Replace the edit layers with a preset, keeping frame and background.
    ApplyPreset {
        json: String,
    },
    /// Replace the whole document with a persisted edit version (snapshot).
    LoadEditVersion {
        json: String,
    },
    Undo,
    Redo,
    /// Make the current document the undo baseline.
    ResetHistory,
}

/// `Ok` holds the per-layer mask errors of a document load
/// (`restore_masks_from_params`); every other mutation has none.
fn apply_mutation(st: &mut EditorState, mutation: Mutation) -> Result<Vec<String>, String> {
    let mut mask_errors = Vec::new();
    match mutation {
        Mutation::AddLayer { kind } => st.add_layer(&kind).map(drop),
        Mutation::DeleteLayer(p) => st.delete_layer(p),
        Mutation::MoveLayer(p) => st.move_layer(p).map(drop),
        Mutation::StepLayer(p) => st.step_layer(p).map(drop),
        Mutation::GroupLayer(p) => st.group_layer(p).map(drop),
        Mutation::Ungroup(p) => st.ungroup(p),
        Mutation::SetGroupCollapsed(p) => st.set_group_collapsed(p),
        Mutation::SetLayerVisible(p) => st.set_layer_visible(p),
        Mutation::SetLayerOpacity(p) => st.set_layer_opacity(p),
        Mutation::RenameLayer(p) => st.rename_layer(p),
        Mutation::ReplaceStack { layers_json } => {
            st.replace_stack(&layers_json).map(|e| mask_errors = e)
        }
        Mutation::ApplyEdit(p) => st.apply_edit(p),
        Mutation::ApplyGradientMask(p) => st.apply_gradient_mask(p),
        Mutation::RemoveMask(p) => st.remove_mask(p),
    Mutation::SetMaskInverted(p) => st.set_mask_inverted(p),
        Mutation::CreateBrushMask(p) => st.create_brush_mask(p),
        Mutation::StampBrushMask(p) => st.stamp_brush_mask(p),
        Mutation::AddTextLayer(p) => {
            st.add_text_layer(p);
            Ok(())
        }
        Mutation::UpdateTextContent(p) => st.update_text_content(p),
        Mutation::UpdateTextStyle(p) => st.update_text_style(p),
        Mutation::SetTextTransform(p) => st.set_text_transform(p),
        Mutation::SetImageTransform(p) => st.set_image_transform(p),
        Mutation::SetFrame(p) => st.set_frame(p),
        Mutation::SetArtboardBackground(p) => st.set_artboard_background(p),
        Mutation::AddFont(p) => {
            st.add_font(p);
            Ok(())
        }
        Mutation::PruneUnusedFonts => {
            st.stack.remove_unused_fonts();
            Ok(())
        }
        Mutation::ApplyPreset { json } => {
            let file = PresetFile::parse(&json)?;
            st.replace_edit_layers(
                file.layers,
                &file.mask_params,
                &file.fonts,
                "cannot load a preset without a loaded image",
            )
            .map(|e| mask_errors = e)
        }
        Mutation::LoadEditVersion { json } => st
            .replace_document(
                serde_json::from_str(&json).map_err(|e| e.to_string())?,
                "cannot load a snapshot without a loaded image",
            )
            .map(|e| mask_errors = e),
        Mutation::Undo => {
            st.history.undo(&mut st.stack);
            Ok(())
        }
        Mutation::Redo => {
            st.history.redo(&mut st.stack);
            Ok(())
        }
        Mutation::ResetHistory => {
            st.history.reset(&st.stack);
            Ok(())
        }
    }?;
    Ok(mask_errors)
}

/// Apply one editor mutation (`MutationRequest` JSON) and record the result
/// in the undo history — the web counterpart of the native `App::edit`. The
/// worker persists and broadcasts afterwards, then throws the returned
/// per-layer mask errors of a document load, if any.
#[wasm_bindgen]
pub fn mutate(request_json: &str) -> Result<Vec<String>, JsValue> {
    let mutation: Mutation = serde_json::from_str(request_json).map_err(js_err)?;
    EDITOR.with(|editor| {
        let st = &mut *editor.borrow_mut();
        let mask_errors = apply_mutation(st, mutation).map_err(js_err)?;
        st.history.record(&st.stack, js_sys::Date::now());
        Ok(mask_errors)
    })
}

/// Apply one editor mutation without recording undo history — a live gesture
/// tick. The gesture records one step when it ends.
#[wasm_bindgen]
pub fn mutate_live(request_json: &str) -> Result<Vec<String>, JsValue> {
    let mutation: Mutation = serde_json::from_str(request_json).map_err(js_err)?;
    EDITOR.with(|editor| {
        let st = &mut *editor.borrow_mut();
        apply_mutation(st, mutation).map_err(js_err)
    })
}

/// Record the current document as its own undo step (the end of a discrete
/// gesture such as a brush stroke).
#[wasm_bindgen]
pub fn record_history_step() {
    EDITOR.with(|editor| {
        let st = &mut *editor.borrow_mut();
        st.history.record_step(&st.stack, js_sys::Date::now());
    });
}

/// Decode `bytes` and make it the open document (fresh undo history).
/// Returns `{ layer_count, canvas_width, canvas_height, source_bit_depth,
/// fingerprint }`.
#[wasm_bindgen]
pub fn load_image_encoded(
    bytes: &[u8],
    file_name: Option<String>,
) -> Result<JsValue, JsValue> {
    let fingerprint = fingerprint_from_bytes(bytes).to_hex();
    let (image, info) =
        load_image_bytes_f32_with_info(bytes, file_name.as_deref()).map_err(js_err)?;
    RENDERER.with(|slot| {
        if let Some(renderer) = slot.borrow().as_ref() {
            renderer.clear_image_cache();
        }
    });
    let mut response = EDITOR.with(|editor| {
        let st = &mut *editor.borrow_mut();
        let response = st.replace_with_working_image(image, info.bit_depth);
        st.history.reset(&st.stack);
        response
    });
    response.fingerprint = Some(fingerprint);
    to_js(&response)
}

/// The `LayerStackInfo` broadcast to the UI as `layer_stack_snapshot`.
#[wasm_bindgen]
pub fn layer_stack_info_json() -> Result<String, JsValue> {
    EDITOR
        .with(|editor| serde_json::to_string(&editor.borrow().layer_stack_info()))
        .map_err(js_err)
}

/// The document's edits in the persisted edit-version shape.
#[wasm_bindgen]
pub fn stack_snapshot_json() -> Result<String, JsValue> {
    EDITOR
        .with(|editor| editor.borrow().stack_snapshot_json())
        .map_err(js_err)
}

/// The document's edits as preset JSON.
#[wasm_bindgen]
pub fn current_preset_json() -> Result<String, JsValue> {
    let file = EDITOR.with(|editor| {
        PresetFile::from_layer_data(non_image_layer_data(&editor.borrow().stack))
    });
    serde_json::to_string(&file).map_err(js_err)
}

/// Validate preset JSON; returns it re-serialized.
#[wasm_bindgen]
pub fn parse_preset_json(json: &str) -> Result<String, JsValue> {
    serde_json::to_string(&PresetFile::parse(json).map_err(js_err)?).map_err(js_err)
}

/// Preset JSON holding the edits of a persisted edit version (snapshot).
#[wasm_bindgen]
pub fn edit_version_preset_json(json: &str) -> Result<String, JsValue> {
    let data: PersistedLayerData = serde_json::from_str(json).map_err(js_err)?;
    serde_json::to_string(&PresetFile::from_layer_data(data)).map_err(js_err)
}

/// `[{ name, json }]` for the presets bundled with every build.
#[wasm_bindgen]
pub fn bundled_presets() -> Result<JsValue, JsValue> {
    let presets: Vec<_> = BUNDLED_PRESETS
        .iter()
        .map(|(name, json)| HashMap::from([("name", *name), ("json", *json)]))
        .collect();
    to_js(&presets)
}

#[wasm_bindgen]
pub fn list_fonts_json() -> Result<String, JsValue> {
    EDITOR
        .with(|editor| serde_json::to_string(&editor.borrow_mut().list_fonts()))
        .map_err(js_err)
}

/// Register the runtime-fetched default font (Noto Sans KR on the web). It is
/// a system font: stripped from saved documents, re-hydrated on load, and kept
/// across opened images.
#[wasm_bindgen]
pub fn set_default_font(family: String, blob: Vec<u8>) {
    EDITOR.with(|editor| {
        let stack = &mut editor.borrow_mut().stack;
        stack.register_system_font(family, blob, true);
        stack.rehydrate_system_fonts();
    });
}

#[wasm_bindgen]
pub async fn init_renderer() -> Result<(), JsValue> {
    if RENDERER.with(|slot| slot.borrow().is_some()) {
        return Ok(());
    }
    let renderer = Rc::new(Renderer::new().await.map_err(js_err)?);
    RENDERER.with(|slot| {
        if slot.borrow().is_none() {
            slot.replace(Some(renderer));
        }
    });
    Ok(())
}

#[wasm_bindgen]
pub fn reset_renderer() {
    RENDERER.with(|slot| slot.replace(None));
}

fn renderer() -> Result<Rc<Renderer>, JsValue> {
    RENDERER
        .with(|slot| slot.borrow().clone())
        .ok_or_else(|| js_err("renderer is not initialized"))
}

fn rendered_frame(pixels: &[u8], width: u32, height: u32) -> Result<JsValue, JsValue> {
    let frame = Object::new();
    Reflect::set(&frame, &"pixels".into(), &Uint8Array::from(pixels))?;
    Reflect::set(&frame, &"width".into(), &width.into())?;
    Reflect::set(&frame, &"height".into(), &height.into())?;
    Ok(frame.into())
}

#[derive(Deserialize)]
struct PreviewRenderRequest {
    target_width: u32,
    target_height: u32,
    crop: Option<FrameRect>,
    /// Render the full source image ignoring the document frame (used while
    /// editing the frame).
    #[serde(default)]
    ignore_frame: bool,
}

#[wasm_bindgen]
pub async fn render_preview_rgba(request: JsValue) -> Result<JsValue, JsValue> {
    let renderer = renderer()?;
    let (mut stack, sources, canvas_width, canvas_height) = EDITOR
        .with(|editor| editor.borrow().render_state())
        .map_err(js_err)?;
    let request: PreviewRenderRequest = if request.is_undefined() || request.is_null() {
        PreviewRenderRequest {
            target_width: canvas_width,
            target_height: canvas_height,
            crop: None,
            ignore_frame: false,
        }
    } else {
        from_js(request)?
    };
    if request.ignore_frame {
        stack.frame = None;
    }
    let pixels = renderer
        .render_stack_preview(
            &stack,
            &sources,
            canvas_width,
            canvas_height,
            request.target_width,
            request.target_height,
            request.crop.map(|crop| PreviewCrop {
                x: crop.x as f32,
                y: crop.y as f32,
                width: crop.width as f32,
                height: crop.height as f32,
            }),
        )
        .await
        .map_err(js_err)?;
    rendered_frame(&pixels, request.target_width, request.target_height)
}

// ── Pure canvas math for the main-thread UI (`CoreMath` in shade-web) ────────

#[wasm_bindgen]
pub fn curve_normalize_interior_point(
    point: JsValue,
    range: JsValue,
) -> Result<JsValue, JsValue> {
    to_js(&curve::normalize_interior_point(
        from_js(point)?,
        from_js(range)?,
    ))
}

#[wasm_bindgen]
pub fn curve_normalize_points(
    points: JsValue,
    range: JsValue,
) -> Result<JsValue, JsValue> {
    let range: CurveRange = from_js(range)?;
    to_js(&curve::normalize_points(
        &from_js::<Vec<ControlPoint>>(points)?,
        range,
    ))
}

#[wasm_bindgen]
pub fn curve_build_lut(points: JsValue, range: JsValue) -> Result<Vec<f64>, JsValue> {
    let range: CurveRange = from_js(range)?;
    Ok(curve::build_lut(&from_js::<Vec<ControlPoint>>(points)?, range).to_vec())
}

#[wasm_bindgen]
pub fn curve_sample_value(lut: &[f64], x: f64) -> Result<f64, JsValue> {
    let lut: &[f64; 256] = lut
        .try_into()
        .map_err(|_| js_err("curve LUT must have 256 entries"))?;
    Ok(curve::sample_curve_value(lut, x))
}

#[wasm_bindgen]
pub fn curve_luminance_histogram(
    width: usize,
    height: usize,
    rgba: &[u8],
) -> Result<JsValue, JsValue> {
    to_js(&curve::build_luminance_histogram(
        width,
        height,
        rgba,
        255.0,
        curve::DEFAULT_HISTOGRAM_BIN_COUNT,
        curve::DEFAULT_HISTOGRAM_SAMPLE_BUDGET,
    ))
}

#[wasm_bindgen]
pub fn crop_resolve_aspect_ratio(
    preset: JsValue,
    canvas_width: f64,
    canvas_height: f64,
) -> Result<Option<f64>, JsValue> {
    let preset: CropAspectRatioPreset = from_js(preset)?;
    Ok(crop::resolve_crop_aspect_ratio(
        preset,
        canvas_width,
        canvas_height,
    ))
}

#[wasm_bindgen]
pub fn crop_drag_frame_handle(
    start: JsValue,
    handle: JsValue,
    delta_x: f64,
    delta_y: f64,
    ratio: Option<f64>,
) -> Result<JsValue, JsValue> {
    let handle: FrameResizeHandle = from_js(handle)?;
    to_js(&crop::drag_frame_handle(
        from_js(start)?,
        handle,
        delta_x,
        delta_y,
        ratio,
    ))
}

#[wasm_bindgen]
pub fn crop_fit_frame_to_aspect_ratio(
    frame: JsValue,
    ratio: f64,
) -> Result<JsValue, JsValue> {
    to_js(&crop::fit_frame_to_aspect_ratio(from_js(frame)?, ratio))
}
