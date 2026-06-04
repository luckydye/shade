use crate::engine::WasmEngine;
use js_sys::{Object, Reflect, Uint8Array};
use serde::{Deserialize, Serialize};
use shade_io::{fingerprint_from_bytes, load_image_bytes_f32_with_info};
use shade_lib::{
    ColorParams, CurveControlPoint, DenoiseParams, Frame, HslParams, LayerStack,
    MaskData, MaskParams, PreviewCrop as GpuPreviewCrop, Renderer, TextureId, ToneParams,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsValue;

thread_local! {
    static ENGINE: RefCell<WasmEngine> = RefCell::new(WasmEngine::new());
    static RENDERER: RefCell<Option<Rc<Renderer>>> = const { RefCell::new(None) };
}

#[derive(Serialize)]
pub struct LayerInfo {
    pub layer_count: usize,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub source_bit_depth: String,
    pub fingerprint: String,
}

#[derive(Clone, Deserialize)]
pub struct PreviewCrop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Deserialize)]
pub struct PreviewRenderRequest {
    pub target_width: u32,
    pub target_height: u32,
    pub crop: Option<PreviewCrop>,
    /// When true, render the full source image ignoring the document frame
    /// (used to preview the whole image while editing the frame).
    pub ignore_frame: Option<bool>,
}

fn text_align_to_str(a: shade_lib::TextAlign) -> &'static str {
    match a {
        shade_lib::TextAlign::Left => "left",
        shade_lib::TextAlign::Center => "center",
        shade_lib::TextAlign::Right => "right",
        shade_lib::TextAlign::Justify => "justify",
    }
}

fn text_anchor_to_str(a: shade_lib::TextAnchor) -> &'static str {
    match a {
        shade_lib::TextAnchor::TopLeft => "top-left",
        shade_lib::TextAnchor::TopCenter => "top-center",
        shade_lib::TextAnchor::TopRight => "top-right",
        shade_lib::TextAnchor::CenterLeft => "center-left",
        shade_lib::TextAnchor::Center => "center",
        shade_lib::TextAnchor::CenterRight => "center-right",
        shade_lib::TextAnchor::BottomLeft => "bottom-left",
        shade_lib::TextAnchor::BottomCenter => "bottom-center",
        shade_lib::TextAnchor::BottomRight => "bottom-right",
        shade_lib::TextAnchor::BaselineLeft => "baseline-left",
        shade_lib::TextAnchor::BaselineCenter => "baseline-center",
        shade_lib::TextAnchor::BaselineRight => "baseline-right",
    }
}

fn apply_preview_request(
    mut stack: shade_lib::LayerStack,
    canvas_width: u32,
    canvas_height: u32,
    request: Option<PreviewRenderRequest>,
) -> (shade_lib::LayerStack, PreviewRenderRequest) {
    let request = request.unwrap_or(PreviewRenderRequest {
        target_width: canvas_width,
        target_height: canvas_height,
        crop: None,
        ignore_frame: None,
    });
    if request.ignore_frame.unwrap_or(false) {
        // The stack is a clone here, so clearing the frame only affects this
        // render; `frame_or_full` then resolves to the full source image.
        stack.frame = None;
    }
    (stack, request)
}

/// Load raw RGBA8 image data into the engine.
/// Returns the texture ID assigned.
#[wasm_bindgen]
pub fn load_image(pixels: &[u8], width: u32, height: u32) -> u64 {
    RENDERER.with(|slot| {
        if let Some(renderer) = slot.borrow().clone() {
            renderer.clear_image_cache();
        }
    });
    ENGINE.with(|e| {
        e.borrow_mut()
            .load_rgba8_image_data(pixels.to_vec(), width, height)
    })
}

#[wasm_bindgen]
pub fn load_image_encoded(
    bytes: &[u8],
    file_name: Option<String>,
) -> Result<JsValue, JsValue> {
    RENDERER.with(|slot| {
        if let Some(renderer) = slot.borrow().clone() {
            renderer.clear_image_cache();
        }
    });
    ENGINE.with(|e| {
        let mut engine = e.borrow_mut();
        let fingerprint = fingerprint_from_bytes(bytes).to_hex();
        let (image, info) = load_image_bytes_f32_with_info(bytes, file_name.as_deref())
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        engine.load_image_data(image);
        serde_wasm_bindgen::to_value(&LayerInfo {
            layer_count: engine.layer_count(),
            canvas_width: engine.canvas_width,
            canvas_height: engine.canvas_height,
            source_bit_depth: info.bit_depth,
            fingerprint,
        })
        .map_err(|err| JsValue::from_str(&err.to_string()))
    })
}

/// Apply tone adjustments to a layer.
#[wasm_bindgen]
pub fn apply_tone(
    layer_idx: usize,
    exposure: f32,
    contrast: f32,
    blacks: f32,
    whites: f32,
    highlights: f32,
    shadows: f32,
    gamma: f32,
) {
    ENGINE.with(|e| {
        e.borrow_mut().apply_tone(
            layer_idx,
            ToneParams {
                exposure,
                contrast,
                blacks,
                whites,
                highlights,
                shadows,
                gamma,
                _pad: 0.0,
            },
        )
    });
}

/// Apply color adjustments to a layer.
#[wasm_bindgen]
pub fn apply_color(
    layer_idx: usize,
    saturation: f32,
    vibrancy: f32,
    temperature: f32,
    tint: f32,
) {
    ENGINE.with(|e| {
        e.borrow_mut().apply_color(
            layer_idx,
            ColorParams {
                saturation,
                vibrancy,
                temperature,
                tint,
            },
        )
    });
}

/// Apply HSL adjustments to a layer.
#[wasm_bindgen]
pub fn apply_hsl(
    layer_idx: usize,
    red_hue: f32,
    red_sat: f32,
    red_lum: f32,
    green_hue: f32,
    green_sat: f32,
    green_lum: f32,
    blue_hue: f32,
    blue_sat: f32,
    blue_lum: f32,
) {
    ENGINE.with(|e| {
        e.borrow_mut().apply_hsl(
            layer_idx,
            HslParams {
                red_hue,
                red_sat,
                red_lum,
                green_hue,
                green_sat,
                green_lum,
                blue_hue,
                blue_sat,
                blue_lum,
            },
        )
    });
}

#[wasm_bindgen]
pub fn apply_curves(layer_idx: usize, control_points: JsValue) -> Result<(), JsValue> {
    let points: Vec<CurveControlPoint> =
        serde_wasm_bindgen::from_value(control_points)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
    ENGINE.with(|e| {
        e.borrow_mut().apply_curves(layer_idx, points);
    });
    Ok(())
}

#[wasm_bindgen]
pub fn apply_ls_curve(layer_idx: usize, control_points: JsValue) -> Result<(), JsValue> {
    let points: Vec<CurveControlPoint> =
        serde_wasm_bindgen::from_value(control_points)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
    ENGINE.with(|e| {
        e.borrow_mut().apply_ls_curve(layer_idx, points);
    });
    Ok(())
}

#[wasm_bindgen]
pub fn apply_vignette(layer_idx: usize, amount: f32) {
    ENGINE.with(|e| e.borrow_mut().apply_vignette(layer_idx, amount));
}

#[wasm_bindgen]
pub fn apply_sharpen(layer_idx: usize, amount: f32) {
    ENGINE.with(|e| e.borrow_mut().apply_sharpen(layer_idx, amount));
}

#[wasm_bindgen]
pub fn apply_grain(layer_idx: usize, amount: f32, size: f32) {
    ENGINE.with(|e| e.borrow_mut().apply_grain(layer_idx, amount, size));
}

#[wasm_bindgen]
pub fn apply_glow(layer_idx: usize, amount: f32) {
    ENGINE.with(|e| e.borrow_mut().apply_glow(layer_idx, amount));
}

#[wasm_bindgen]
pub fn apply_denoise(
    layer_idx: usize,
    luma_strength: f32,
    chroma_strength: f32,
    mode: u32,
) {
    ENGINE.with(|e| {
        e.borrow_mut().apply_denoise(
            layer_idx,
            DenoiseParams {
                luma_strength,
                chroma_strength,
                mode,
                _pad: 0.0,
            },
        )
    });
}

/// Get layer count.
#[wasm_bindgen]
pub fn get_layer_count() -> usize {
    ENGINE.with(|e| e.borrow().layer_count())
}

/// Get canvas dimensions as [width, height].
#[wasm_bindgen]
pub fn get_canvas_size() -> Vec<u32> {
    ENGINE.with(|e| {
        let eng = e.borrow();
        vec![eng.canvas_width, eng.canvas_height]
    })
}

#[wasm_bindgen]
pub async fn init_renderer() -> Result<(), JsValue> {
    if RENDERER.with(|renderer| renderer.borrow().is_some()) {
        return Ok(());
    }
    let renderer = Rc::new(
        Renderer::new()
            .await
            .map_err(|err| JsValue::from_str(&err.to_string()))?,
    );
    RENDERER.with(|slot| {
        if slot.borrow().is_none() {
            slot.replace(Some(renderer));
        }
    });
    Ok(())
}

#[wasm_bindgen]
pub fn reset_renderer() {
    RENDERER.with(|slot| {
        slot.replace(None);
    });
}

/// Set layer visibility.
#[wasm_bindgen]
pub fn set_layer_visible(layer_idx: usize, visible: bool) {
    ENGINE.with(|e| {
        let mut eng = e.borrow_mut();
        if let Some(layer) = eng.stack.layers.get_mut(layer_idx) {
            layer.visible = visible;
            eng.stack.generation += 1;
        }
    });
}

/// Set layer opacity (0.0–1.0).
#[wasm_bindgen]
pub fn set_layer_opacity(layer_idx: usize, opacity: f32) {
    ENGINE.with(|e| {
        let mut eng = e.borrow_mut();
        if let Some(layer) = eng.stack.layers.get_mut(layer_idx) {
            layer.opacity = opacity.clamp(0.0, 1.0);
            eng.stack.generation += 1;
        }
    });
}

#[wasm_bindgen]
pub fn move_layer(from_idx: usize, to_idx: usize) -> usize {
    ENGINE.with(|e| {
        let mut eng = e.borrow_mut();
        let len = eng.stack.layers.len();
        assert!(from_idx < len, "source index out of bounds");
        assert!(to_idx <= len, "target index out of bounds");
        if to_idx == from_idx || to_idx == from_idx + 1 {
            return from_idx;
        }
        let entry = eng.stack.layers.remove(from_idx);
        let insert_idx = if to_idx > from_idx {
            to_idx - 1
        } else {
            to_idx
        };
        eng.stack.layers.insert(insert_idx, entry);
        eng.stack.generation += 1;
        insert_idx
    })
}

#[wasm_bindgen]
pub fn add_layer(kind: String) -> usize {
    ENGINE.with(|e| e.borrow_mut().add_layer(&kind))
}

#[wasm_bindgen]
pub fn delete_layer(layer_idx: usize) {
    ENGINE.with(|e| e.borrow_mut().delete_layer(layer_idx));
}

#[wasm_bindgen]
pub fn rename_layer(layer_idx: usize, name: Option<String>) {
    ENGINE.with(|e| e.borrow_mut().rename_layer(layer_idx, name));
}

// ── Text layers & fonts ─────────────────────────────────────────────────

#[wasm_bindgen]
pub fn add_font(family: String, blob: Vec<u8>) -> u64 {
    ENGINE.with(|e| e.borrow_mut().add_font(&family, blob))
}

/// Returns a JSON array of `{font_id, family, blob_hash, is_default, is_system}`
/// entries. `is_system` marks the bundled fonts (Inter + Noto) so the picker can
/// group them under "System"; `is_default` marks the single preferred default
/// new text seeds from.
#[wasm_bindgen]
pub fn list_fonts_json() -> String {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        // Guarantee the bundled system fonts are always registered (and thus
        // always selectable), even on projects with only uploaded fonts.
        let default_id = e.ensure_system_fonts();
        let entries: Vec<_> = e
            .list_fonts()
            .into_iter()
            .map(|(id, family, hash, system)| {
                serde_json::json!({
                    "font_id": id,
                    "family": family,
                    "blob_hash": hash.to_string(),
                    "is_default": id == default_id,
                    "is_system": system,
                })
            })
            .collect();
        serde_json::to_string(&entries).expect("font list serialization failed")
    })
}

/// Register a runtime-fetched font as the preferred default system font (the
/// lazily-loaded Noto Sans KR on the web build) and return its FontId. The blob
/// is marked a system font, so it is stripped from saved documents and
/// re-hydrated from this registration on load.
#[wasm_bindgen]
pub fn set_default_font(family: String, blob: Vec<u8>) -> u64 {
    ENGINE.with(|e| e.borrow_mut().register_system_font(&family, blob, true))
}

#[wasm_bindgen]
pub fn add_text_layer(content: String, font_id: u64, size_px: f32) -> usize {
    ENGINE.with(|e| e.borrow_mut().add_text_layer(&content, font_id, size_px))
}

#[wasm_bindgen]
pub fn update_text_content(layer_idx: usize, content: String) {
    ENGINE.with(|e| e.borrow_mut().update_text_content(layer_idx, &content));
}

/// Update text style fields. Pass JSON with optional fields:
/// `{ font_id?, size_px?, line_height?, letter_spacing?, max_width? (null clears),
///    align? ("left"|"center"|"right"|"justify"), anchor? (12 named anchors),
///    weight? (100..=900), italic?, color? ([f32; 4] linear-sRGB straight-alpha) }`.
#[wasm_bindgen]
pub fn update_text_style_json(layer_idx: usize, json: String) -> Result<(), JsValue> {
    use shade_lib::{TextAlign, TextAnchor};
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Patch {
        #[serde(default)]
        font_id: Option<u64>,
        #[serde(default)]
        size_px: Option<f32>,
        #[serde(default)]
        line_height: Option<f32>,
        #[serde(default)]
        letter_spacing: Option<f32>,
        // `Some(None)` clears max_width; `None` leaves it untouched.
        #[serde(default, deserialize_with = "deser_double_option")]
        max_width: Option<Option<f32>>,
        #[serde(default)]
        align: Option<String>,
        #[serde(default)]
        anchor: Option<String>,
        #[serde(default)]
        weight: Option<u16>,
        #[serde(default)]
        italic: Option<bool>,
        #[serde(default)]
        color: Option<[f32; 4]>,
    }
    fn deser_double_option<'de, D>(d: D) -> Result<Option<Option<f32>>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Option::<f32>::deserialize(d).map(Some)
    }

    let patch: Patch =
        serde_json::from_str(&json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let align = patch
        .align
        .as_deref()
        .map(|s| match s {
            "left" => Ok(TextAlign::Left),
            "center" => Ok(TextAlign::Center),
            "right" => Ok(TextAlign::Right),
            "justify" => Ok(TextAlign::Justify),
            other => Err(JsValue::from_str(&format!("unknown text align: {other}"))),
        })
        .transpose()?;
    let anchor = patch
        .anchor
        .as_deref()
        .map(|s| match s {
            "top-left" => Ok(TextAnchor::TopLeft),
            "top-center" => Ok(TextAnchor::TopCenter),
            "top-right" => Ok(TextAnchor::TopRight),
            "center-left" => Ok(TextAnchor::CenterLeft),
            "center" => Ok(TextAnchor::Center),
            "center-right" => Ok(TextAnchor::CenterRight),
            "bottom-left" => Ok(TextAnchor::BottomLeft),
            "bottom-center" => Ok(TextAnchor::BottomCenter),
            "bottom-right" => Ok(TextAnchor::BottomRight),
            "baseline-left" => Ok(TextAnchor::BaselineLeft),
            "baseline-center" => Ok(TextAnchor::BaselineCenter),
            "baseline-right" => Ok(TextAnchor::BaselineRight),
            other => Err(JsValue::from_str(&format!("unknown text anchor: {other}"))),
        })
        .transpose()?;
    ENGINE.with(|e| {
        e.borrow_mut().update_text_style(
            layer_idx,
            patch.font_id,
            patch.size_px,
            patch.line_height,
            patch.letter_spacing,
            patch.max_width,
            align,
            anchor,
            patch.weight,
            patch.italic,
            patch.color,
        );
    });
    Ok(())
}

#[wasm_bindgen]
pub fn set_text_transform(
    layer_idx: usize,
    tx: f32,
    ty: f32,
    scale_x: f32,
    scale_y: f32,
    rotation: f32,
) {
    ENGINE.with(|e| {
        e.borrow_mut()
            .set_text_transform(layer_idx, tx, ty, scale_x, scale_y, rotation);
    });
}

#[wasm_bindgen]
pub fn prune_unused_fonts() -> usize {
    ENGINE.with(|e| e.borrow_mut().prune_unused_fonts())
}

#[wasm_bindgen]
pub fn apply_linear_gradient_mask(layer_idx: usize, x1: f32, y1: f32, x2: f32, y2: f32) {
    ENGINE.with(|e| {
        e.borrow_mut()
            .apply_gradient_mask(layer_idx, MaskParams::Linear { x1, y1, x2, y2 })
    });
}

#[wasm_bindgen]
pub fn apply_radial_gradient_mask(layer_idx: usize, cx: f32, cy: f32, radius: f32) {
    ENGINE.with(|e| {
        e.borrow_mut()
            .apply_gradient_mask(layer_idx, MaskParams::Radial { cx, cy, radius })
    });
}

#[wasm_bindgen]
pub fn remove_mask(layer_idx: usize) {
    ENGINE.with(|e| e.borrow_mut().remove_mask(layer_idx));
}

#[wasm_bindgen]
pub fn create_brush_mask(layer_idx: usize) {
    ENGINE.with(|e| e.borrow_mut().create_brush_mask(layer_idx));
}

#[wasm_bindgen]
pub fn stamp_brush_mask(
    layer_idx: usize,
    cx: f32,
    cy: f32,
    radius: f32,
    softness: f32,
    erase: bool,
) {
    ENGINE.with(|e| {
        e.borrow_mut()
            .stamp_brush_mask(layer_idx, cx, cy, radius, softness, erase)
    });
}

#[wasm_bindgen]
pub fn set_frame(x: f32, y: f32, width: f32, height: f32) {
    ENGINE.with(|e| e.borrow_mut().set_frame(x, y, width, height));
}

#[wasm_bindgen]
pub fn set_background_color(r: f32, g: f32, b: f32, a: f32) {
    ENGINE.with(|e| e.borrow_mut().set_background_color(Some([r, g, b, a])));
}

#[wasm_bindgen]
pub fn clear_background_color() {
    ENGINE.with(|e| e.borrow_mut().set_background_color(None));
}

#[wasm_bindgen]
pub fn set_image_transform(
    layer_idx: usize,
    tx: f32,
    ty: f32,
    scale_x: f32,
    scale_y: f32,
    rotation: f32,
) {
    ENGINE.with(|e| {
        e.borrow_mut()
            .set_image_transform(layer_idx, tx, ty, scale_x, scale_y, rotation);
    });
}

/// Returns a JSON string describing the current layer stack.
#[wasm_bindgen]
pub fn get_stack_json() -> String {
    ENGINE.with(|e| {
        let eng = e.borrow();
        let has_text = eng
            .stack
            .layers
            .iter()
            .any(|l| matches!(l.layer, shade_lib::Layer::Text { .. }));
        let mut layout_engine = if has_text {
            shade_lib::TextLayoutEngine::new(&eng.stack.fonts).ok()
        } else {
            None
        };
        let layers: Vec<serde_json::Value> = eng
            .stack
            .layers
            .iter()
            .map(|l| {
                let mask_params = l
                    .mask
                    .and_then(|id| eng.stack.mask_params.get(&id))
                    .map(|params| match params {
                        MaskParams::Linear { x1, y1, x2, y2 } => serde_json::json!({
                            "kind": "linear",
                            "x1": x1,
                            "y1": y1,
                            "x2": x2,
                            "y2": y2,
                            "cx": serde_json::Value::Null,
                            "cy": serde_json::Value::Null,
                            "radius": serde_json::Value::Null,
                        }),
                        MaskParams::Radial { cx, cy, radius } => serde_json::json!({
                            "kind": "radial",
                            "x1": serde_json::Value::Null,
                            "y1": serde_json::Value::Null,
                            "x2": serde_json::Value::Null,
                            "y2": serde_json::Value::Null,
                            "cx": cx,
                            "cy": cy,
                            "radius": radius,
                        }),
                        MaskParams::Brush { .. } => serde_json::json!({
                            "kind": "brush",
                            "x1": serde_json::Value::Null,
                            "y1": serde_json::Value::Null,
                            "x2": serde_json::Value::Null,
                            "y2": serde_json::Value::Null,
                            "cx": serde_json::Value::Null,
                            "cy": serde_json::Value::Null,
                            "radius": serde_json::Value::Null,
                        }),
                    });
                let adjustments = match &l.layer {
                    shade_lib::Layer::Adjustment { ops } => {
                        let mut tone = None;
                        let mut color = None;
                        let mut hsl = None;
                        let mut curves = None;
                        let mut ls_curve = None;
                        let mut vignette = None;
                        let mut sharpen = None;
                        let mut grain = None;
                        let mut glow = None;
                        let mut denoise = None;
                        for op in ops {
                            match op {
                                shade_lib::AdjustmentOp::Tone {
                                    exposure,
                                    contrast,
                                    blacks,
                                    whites,
                                    highlights,
                                    shadows,
                                    gamma,
                                } => {
                                    tone = Some(serde_json::json!({
                                        "exposure": exposure,
                                        "contrast": contrast,
                                        "blacks": blacks,
                                        "whites": whites,
                                        "highlights": highlights,
                                        "shadows": shadows,
                                        "gamma": gamma,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Color(params) => {
                                    color = Some(serde_json::json!({
                                        "saturation": params.saturation,
                                        "vibrancy": params.vibrancy,
                                        "temperature": params.temperature,
                                        "tint": params.tint,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Hsl(params) => {
                                    hsl = Some(serde_json::json!({
                                        "red_hue": params.red_hue,
                                        "red_sat": params.red_sat,
                                        "red_lum": params.red_lum,
                                        "green_hue": params.green_hue,
                                        "green_sat": params.green_sat,
                                        "green_lum": params.green_lum,
                                        "blue_hue": params.blue_hue,
                                        "blue_sat": params.blue_sat,
                                        "blue_lum": params.blue_lum,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Curves {
                                    lut_r,
                                    lut_g,
                                    lut_b,
                                    lut_master,
                                    per_channel,
                                    control_points,
                                } => {
                                    curves = Some(serde_json::json!({
                                        "lut_r": lut_r,
                                        "lut_g": lut_g,
                                        "lut_b": lut_b,
                                        "lut_master": lut_master,
                                        "per_channel": per_channel,
                                        "control_points": control_points,
                                    }));
                                }
                                shade_lib::AdjustmentOp::LsCurve {
                                    lut,
                                    control_points,
                                } => {
                                    ls_curve = Some(serde_json::json!({
                                        "lut": lut,
                                        "control_points": control_points,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Vignette(params) => {
                                    vignette = Some(serde_json::json!({
                                        "amount": params.amount,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Sharpen(params) => {
                                    sharpen = Some(serde_json::json!({
                                        "amount": params.amount,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Grain(params) => {
                                    grain = Some(serde_json::json!({
                                        "amount": params.amount,
                                        "size": params.size,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Glow(params) => {
                                    glow = Some(serde_json::json!({
                                        "amount": params.amount,
                                    }));
                                }
                                shade_lib::AdjustmentOp::Denoise(params) => {
                                    denoise = Some(serde_json::json!({
                                        "luma_strength": params.luma_strength,
                                        "chroma_strength": params.chroma_strength,
                                        "mode": params.mode,
                                    }));
                                }
                            }
                        }
                        Some(serde_json::json!({
                            "tone": tone,
                            "curves": curves,
                            "ls_curve": ls_curve,
                            "color": color,
                            "vignette": vignette,
                            "sharpen": sharpen,
                            "grain": grain,
                            "glow": glow,
                            "hsl": hsl,
                            "denoise": denoise,
                        }))
                    }
                    _ => None,
                };
                serde_json::json!({
                    "kind": match &l.layer {
                        shade_lib::Layer::Image { .. } => "image",
                        shade_lib::Layer::Adjustment { .. } => "adjustment",
                        shade_lib::Layer::Text { .. } => "text",
                    },
                    "name": l.name.clone(),
                    "visible": l.visible,
                    "opacity": l.opacity,
                    "has_mask": l.mask.is_some(),
                    "mask_params": mask_params,
                    "transform": match &l.layer {
                        shade_lib::Layer::Image { transform, .. } => Some(serde_json::json!({
                            "tx": transform.tx,
                            "ty": transform.ty,
                            "scale_x": transform.scale_x,
                            "scale_y": transform.scale_y,
                            "rotation": transform.rotation,
                        })),
                        _ => None,
                    },
                    "text": match &l.layer {
                        shade_lib::Layer::Text { content, style, transform } => {
                            let bounds = layout_engine
                                .as_mut()
                                .and_then(|e| e.layout(content, style).ok())
                                .and_then(|placed| shade_lib::compute_text_aabb(&placed))
                                .map(|b| serde_json::json!({
                                    "x": b.x + transform.tx,
                                    "y": b.y + transform.ty,
                                    "width": b.width,
                                    "height": b.height,
                                }));
                            Some(serde_json::json!({
                                "content": content.text,
                                "style": {
                                    "font_id": style.font_id,
                                    "size_px": style.size_px,
                                    "line_height": style.line_height,
                                    "letter_spacing": style.letter_spacing,
                                    "max_width": style.max_width,
                                    "align": text_align_to_str(style.align),
                                    "anchor": text_anchor_to_str(style.anchor),
                                    "weight": style.weight,
                                    "italic": style.italic,
                                    "color": style.color,
                                },
                                "transform": {
                                    "tx": transform.tx,
                                    "ty": transform.ty,
                                    "scale_x": transform.scale_x,
                                    "scale_y": transform.scale_y,
                                    "rotation": transform.rotation,
                                },
                                "bounds": bounds,
                            }))
                        }
                        _ => None,
                    },
                    "adjustments": adjustments,
                })
            })
            .collect();
        let frame = eng.stack.frame.map(|f| {
            serde_json::json!({
                "x": f.x,
                "y": f.y,
                "width": f.width,
                "height": f.height,
            })
        });
        serde_json::json!({
            "layers": layers,
            "canvas_width": eng.canvas_width,
            "canvas_height": eng.canvas_height,
            "frame": frame,
            "background_color": eng.stack.background_color,
            "generation": eng.stack.generation,
        })
        .to_string()
    })
}

#[derive(Serialize, Deserialize)]
struct StackSnapshot {
    layers: Vec<shade_lib::LayerEntry>,
    mask_params: HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
    #[serde(default)]
    fonts: HashMap<shade_lib::FontId, shade_lib::FontEntry>,
    #[serde(default)]
    frame: Option<Frame>,
    #[serde(default)]
    background_color: Option<[f32; 4]>,
    /// Transform of the (excluded) base image layer, persisted separately since
    /// the image layer itself is rebuilt from the source on load.
    #[serde(default)]
    image_transform: Option<shade_lib::AffineTransform>,
}

fn referenced_text_fonts(
    stack: &shade_lib::LayerStack,
    layers: &[shade_lib::LayerEntry],
) -> HashMap<shade_lib::FontId, shade_lib::FontEntry> {
    let mut fonts = HashMap::new();
    for entry in layers {
        if let shade_lib::Layer::Text { style, .. } = &entry.layer {
            if let Some(font) = stack.fonts.get(&style.font_id) {
                fonts.insert(style.font_id, font.clone());
            }
        }
    }
    fonts
}

#[wasm_bindgen]
pub fn get_stack_snapshot_json() -> String {
    ENGINE.with(|e| {
        let eng = e.borrow();
        let non_image: Vec<_> = eng
            .stack
            .layers
            .iter()
            .filter(|l| !matches!(l.layer, shade_lib::Layer::Image { .. }))
            .cloned()
            .collect();
        let mut mp = HashMap::new();
        for layer in &non_image {
            if let Some(mask_id) = layer.mask {
                if let Some(params) = eng.stack.mask_params.get(&mask_id) {
                    let params = match params {
                        MaskParams::Brush { width, height, .. } => {
                            let pixels = eng
                                .stack
                                .masks
                                .get(&mask_id)
                                .expect("brush mask data missing")
                                .pixels
                                .clone();
                            MaskParams::Brush {
                                width: *width,
                                height: *height,
                                pixels: pixels.to_vec(),
                            }
                        }
                        _ => params.clone(),
                    };
                    mp.insert(mask_id, params);
                }
            }
        }
        let fonts = referenced_text_fonts(&eng.stack, &non_image);
        let image_transform = eng.stack.layers.iter().find_map(|l| match &l.layer {
            shade_lib::Layer::Image { transform, .. } => Some(transform.clone()),
            _ => None,
        });
        serde_json::to_string(&StackSnapshot {
            layers: non_image,
            mask_params: mp,
            fonts,
            frame: eng.stack.frame,
            background_color: eng.stack.background_color,
            image_transform,
        })
        .expect("stack snapshot serialization failed")
    })
}

#[wasm_bindgen]
pub fn replace_stack_json(json: &str) -> Result<(), JsValue> {
    let snap: StackSnapshot =
        serde_json::from_str(json).map_err(|err| JsValue::from_str(&err.to_string()))?;
    ENGINE.with(|e| {
        let mut eng = e.borrow_mut();
        eng.replace_non_image_layers(snap.layers, snap.mask_params);
        // Register the bundled system fonts (Inter + the runtime-fetched Noto)
        // before restoring, so stripped snapshot entries merge into live
        // deterministic ids without dropping runtime-fetched bytes.
        eng.ensure_system_fonts();
        eng.stack.restore_fonts(&snap.fonts);
        eng.stack.backfill_missing_text_fonts();
        eng.stack.frame = snap.frame;
        eng.stack.background_color = snap.background_color;
        if let Some(transform) = snap.image_transform {
            for entry in eng.stack.layers.iter_mut() {
                if let shade_lib::Layer::Image {
                    transform: image_transform,
                    ..
                } = &mut entry.layer
                {
                    *image_transform = transform;
                    break;
                }
            }
            eng.stack.generation += 1;
        }
    });
    Ok(())
}

#[wasm_bindgen]
pub async fn render_preview_rgba(request: JsValue) -> Result<JsValue, JsValue> {
    let request: Option<PreviewRenderRequest> =
        if request.is_undefined() || request.is_null() {
            None
        } else {
            Some(
                serde_wasm_bindgen::from_value(request)
                    .map_err(|err| JsValue::from_str(&err.to_string()))?,
            )
        };
    let renderer = RENDERER
        .with(|slot| slot.borrow().clone())
        .ok_or_else(|| JsValue::from_str("renderer is not initialized"))?;
    let (stack, sources, canvas_width, canvas_height) =
        ENGINE.with(|engine| engine.borrow().snapshot_render_state());
    if canvas_width == 0 || canvas_height == 0 {
        return Err(JsValue::from_str("no image loaded"));
    }
    let (stack, request) =
        apply_preview_request(stack, canvas_width, canvas_height, request);
    let pixels = renderer
        .render_stack_preview(
            &stack,
            &sources,
            canvas_width,
            canvas_height,
            request.target_width,
            request.target_height,
            request.crop.map(|crop| GpuPreviewCrop {
                x: crop.x,
                y: crop.y,
                width: crop.width,
                height: crop.height,
            }),
        )
        .await
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    let frame = Object::new();
    Reflect::set(
        &frame,
        &JsValue::from_str("pixels"),
        &Uint8Array::from(pixels.as_slice()),
    )?;
    Reflect::set(
        &frame,
        &JsValue::from_str("width"),
        &JsValue::from_f64(request.target_width as f64),
    )?;
    Reflect::set(
        &frame,
        &JsValue::from_str("height"),
        &JsValue::from_f64(request.target_height as f64),
    )?;
    Ok(frame.into())
}

/// Render a snapshot thumbnail from raw image bytes and persisted layers.
/// Creates its own stack — does not affect the shared editor engine state.
#[wasm_bindgen]
pub async fn render_snapshot_thumbnail(
    bytes: Vec<u8>,
    file_name: Option<String>,
    layers_json: String,
    target_width: u32,
    target_height: u32,
) -> Result<JsValue, JsValue> {
    let renderer = RENDERER
        .with(|slot| slot.borrow().clone())
        .ok_or_else(|| JsValue::from_str("renderer is not initialized"))?;
    let (image, _info) = load_image_bytes_f32_with_info(&bytes, file_name.as_deref())
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    let snap: StackSnapshot = serde_json::from_str(&layers_json)
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    let canvas_width = image.width;
    let canvas_height = image.height;
    let texture_id: TextureId = 1;
    let mut stack = LayerStack::new();
    stack.add_image_layer(texture_id, canvas_width, canvas_height);
    stack.layers.extend(snap.layers.clone());
    stack.frame = snap.frame;
    stack.background_color = snap.background_color;
    stack.restore_fonts(&snap.fonts);
    // Refill the runtime-fetched default font (web: Noto) into this one-off
    // render stack; the snapshot only carries a stripped entry for it.
    ENGINE.with(|e| e.borrow().apply_default_font_to(&mut stack));
    stack.backfill_missing_text_fonts();
    if let Some(transform) = snap.image_transform.clone() {
        if let shade_lib::Layer::Image {
            transform: image_transform,
            ..
        } = &mut stack.layers[0].layer
        {
            *image_transform = transform;
        }
    }
    let base_idx = 1;
    for i in base_idx..stack.layers.len() {
        let Some(old_id) = stack.layers[i].mask else {
            continue;
        };
        let Some(params) = snap.mask_params.get(&old_id) else {
            stack.layers[i].mask = None;
            continue;
        };
        let mask = match params {
            MaskParams::Linear { x1, y1, x2, y2 } => {
                let mut m = MaskData::new_empty(canvas_width, canvas_height);
                m.fill_linear_gradient(*x1, *y1, *x2, *y2);
                m
            }
            MaskParams::Radial { cx, cy, radius } => {
                let mut m = MaskData::new_empty(canvas_width, canvas_height);
                m.fill_radial_gradient(*cx, *cy, *radius);
                m
            }
            MaskParams::Brush {
                width: bw,
                height: bh,
                pixels,
            } => MaskData {
                width: *bw,
                height: *bh,
                pixels: pixels.clone().into(),
            },
        };
        stack.set_mask_with_params(i, mask, params.clone());
    }
    let sources = HashMap::from([(texture_id, image)]);
    // The thumbnail must show the cropped/expanded output region (the frame),
    // not the full source. The renderer's output region is the viewport `crop`,
    // so render the frame region and size the output to the frame's aspect ratio
    // within the requested box (avoids distortion when the frame isn't the full
    // image).
    let frame = stack.frame_or_full(canvas_width, canvas_height);
    let fit = (target_width as f32 / frame.width.max(1.0))
        .min(target_height as f32 / frame.height.max(1.0));
    let out_width = ((frame.width.max(1.0) * fit).round() as u32).max(1);
    let out_height = ((frame.height.max(1.0) * fit).round() as u32).max(1);
    let pixels = renderer
        .render_stack_preview(
            &stack,
            &sources,
            canvas_width,
            canvas_height,
            out_width,
            out_height,
            Some(GpuPreviewCrop {
                x: frame.x,
                y: frame.y,
                width: frame.width,
                height: frame.height,
            }),
        )
        .await
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    let result = Object::new();
    Reflect::set(
        &result,
        &JsValue::from_str("pixels"),
        &Uint8Array::from(pixels.as_slice()),
    )?;
    Reflect::set(
        &result,
        &JsValue::from_str("width"),
        &JsValue::from_f64(out_width as f64),
    )?;
    Reflect::set(
        &result,
        &JsValue::from_str("height"),
        &JsValue::from_f64(out_height as f64),
    )?;
    Ok(result.into())
}
