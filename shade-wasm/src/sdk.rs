//! Ergonomic, multi-instance, strongly-typed WebGPU/WASM SDK for `libshade`.
//!
//! Exposes [`ShadeDocument`] and [`ShadeRenderer`] alongside generated
//! TypeScript definitions for every `Edit`, `AdjustmentOp`, and parameter struct.

use js_sys::{Object, Reflect, Uint8Array};
use libshade::document::{Document, Edit, EditData, LayerKind, Preset};
use libshade::{
    ColorParams, ColorWheel, FloatImage, Region, RenderRequest, Renderer, TextureId, ToneParams,
};
use serde::{Deserialize, Serialize};
use shade_io::load_image_bytes_f32_with_info;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;

const BASE_TEXTURE_ID: TextureId = 1;

fn js_err(error: impl ToString) -> JsValue {
    JsValue::from_str(&error.to_string())
}

fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsValue> {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(js_err)
}

fn from_js<T: serde::de::DeserializeOwned>(value: JsValue) -> Result<T, JsValue> {
    serde_wasm_bindgen::from_value(value).map_err(js_err)
}

#[wasm_bindgen(typescript_custom_section)]
const TS_SDK_TYPES: &'static str = r#"
export type LayerId = number;
export type TextureId = number;
export type FontId = number;

export interface ToneParams {
  /** Exposure shift in EV stops (-5..=5, neutral 0). */
  exposure: number;
  /** Contrast around 18% mid-grey (-1..=1, neutral 0). */
  contrast: number;
  /** Additive shadow-floor offset (-0.1..=0.1, neutral 0). */
  blacks: number;
  /** Additive highlight-ceiling offset (-0.1..=0.1, neutral 0). */
  whites: number;
  /** Highlight compression in EV stops (-1..=1, neutral 0). */
  highlights: number;
  /** Shadow lift in EV stops (-1..=1, neutral 0). */
  shadows: number;
  /** Mid-grey-pivoted gamma exponent (0..=2, neutral 1). */
  gamma: number;
}

export interface ColorWheel {
  /** Vectorscope +Cb (-1..=1, neutral 0). */
  x: number;
  /** Vectorscope -Cr (-1..=1, neutral 0). */
  y: number;
  /** Zone exposure in EV stops (-2..=2, neutral 0). */
  exposure: number;
  /** Zone saturation multiplier (0..=2, neutral 1). */
  saturation: number;
}

export interface ColorParams {
  /** Global saturation multiplier (0..=2, neutral 1). */
  saturation: number;
  /** Vibrancy boost (-1..=1, neutral 0). */
  vibrancy: number;
  /** White-balance warm/cool shift (-1..=1, neutral 0). */
  temperature: number;
  /** White-balance green/magenta shift (-1..=1, neutral 0). */
  tint: number;
  lift: ColorWheel;
  gamma: ColorWheel;
  gain: ColorWheel;
}

export interface CurveControlPoint {
  x: number;
  y: number;
}

export interface CurveParams {
  control_points: CurveControlPoint[];
}

export interface HslParams {
  red_hue: number;
  red_sat: number;
  red_lum: number;
  green_hue: number;
  green_sat: number;
  green_lum: number;
  blue_hue: number;
  blue_sat: number;
  blue_lum: number;
}

export interface VignetteParams {
  /** Darkening strength (0..=1, default 0). */
  amount: number;
  /** Radial midpoint (0..=1, default 0.5). */
  midpoint: number;
  /** Falloff softness (0..=1, default 0.2). */
  feather: number;
  /** Aspect ratio (1 = circular, < 1 = elliptical, default 1). */
  roundness: number;
}

export interface SharpenParams {
  /** Sharpening strength (0..=1, default 0). */
  amount: number;
  /** Edge threshold (0..=1, default 0). */
  threshold: number;
}

export interface GrainParams {
  /** Grain intensity (0..=1, default 0). */
  amount: number;
  /** Particle size in pixels (1..=8, default 1). */
  size: number;
  /** Tonal rolloff weighting (0..=1, default 0.5). */
  roughness: number;
  /** Noise seed (default 0). */
  seed: number;
}

export interface GlowParams {
  /** Highlight bloom strength (0..=1, default 0). */
  amount: number;
}

/** 0 = Bilateral (fast preview), 1 = NonLocalMeans (high quality export). */
export type DenoiseMode = 0 | 1;

export interface DenoiseParams {
  luma_strength: number;
  chroma_strength: number;
  mode: DenoiseMode;
}

export type AdjustmentOp =
  | { Tone: ToneParams }
  | { Curves: CurveParams }
  | { LsCurve: CurveParams }
  | { Color: ColorParams }
  | { Vignette: VignetteParams }
  | { Sharpen: SharpenParams }
  | { Grain: GrainParams }
  | { Glow: GlowParams }
  | { Hsl: HslParams }
  | { Denoise: DenoiseParams };

export type BlendMode =
  | "Normal"
  | "Multiply"
  | "Screen"
  | "Overlay"
  | "SoftLight"
  | "HardLight"
  | "Darken"
  | "Lighten"
  | "Difference"
  | "Exclusion"
  | "ColorDodge"
  | "ColorBurn";

export interface AffineTransform {
  tx: number;
  ty: number;
  scale_x: number;
  scale_y: number;
  rotation: number;
}

export interface Frame {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type NewMask =
  | { Linear: { x1: number; y1: number; x2: number; y2: number } }
  | { Radial: { cx: number; cy: number; radius: number } }
  | "Brush"
  | { Subject: { pixels: number[] } };

export type Edit =
  | { AddAdjustmentLayer: { ops: AdjustmentOp[] } }
  | { AddImageLayer: { texture_id: TextureId; asset: string; width: number; height: number; name?: string | null } }
  | { AddTextLayer: { content: string; font_id: FontId; size_px: number } }
  | { DeleteLayer: { layer: LayerId } }
  | { MoveLayer: { layer: LayerId; to: number } }
  | { StepLayer: { layer: LayerId; up: boolean } }
  | { GroupLayer: { layer: LayerId } }
  | { Ungroup: { group: LayerId } }
  | { SetGroupCollapsed: { group: LayerId; collapsed: boolean } }
  | { SetLayerVisible: { layer: LayerId; visible: boolean } }
  | { SetLayerOpacity: { layer: LayerId; opacity: number } }
  | { RenameLayer: { layer: LayerId; name?: string | null } }
  | { SetBlendMode: { layer: LayerId; blend_mode: BlendMode } }
  | { SetAdjustment: { layer: LayerId; op: AdjustmentOp } }
  | { SetMask: { layer: LayerId; mask: NewMask } }
  | { RemoveMask: { layer: LayerId } }
  | { SetMaskInverted: { layer: LayerId; inverted: boolean } }
  | { TransferMask: { from: LayerId; to: LayerId; copy: boolean } }
  | { StampBrush: { layer: LayerId; cx: number; cy: number; radius: number; softness: number; erase: boolean } }
  | { SetTextContent: { layer: LayerId; content: string } }
  | { SetTextTransform: { layer: LayerId; transform: AffineTransform } }
  | { SetImageTransform: { layer: LayerId; transform: AffineTransform } }
  | { SetFrame: Frame }
  | { SetBackground: [number, number, number, number] | null };

export interface RenderOptions {
  /** Target output width in pixels (defaults to document width). */
  width?: number;
  /** Target output height in pixels (defaults to document height). */
  height?: number;
  /** Optional canvas sub-region to render. */
  region?: { x: number; y: number; width: number; height: number };
  /** Render the full canvas ignoring the document crop frame. */
  ignore_frame?: boolean;
  /** Render the source image with all adjustment layers hidden. */
  hide_adjustments?: boolean;
}

export interface RenderedFrame {
  /** Tightly packed sRGB RGBA8 pixels (`width * height * 4` bytes). */
  pixels: Uint8Array;
  width: number;
  height: number;
}

export interface LayerSummary {
  id: LayerId;
  kind: "image" | "adjustment" | "text" | "group";
  name: string | null;
  visible: boolean;
  opacity: number;
  has_mask: boolean;
}
"#;

/// Neutral `ToneParams` (`gamma: 1.0`, all offsets `0.0`).
#[wasm_bindgen(js_name = neutralTone, unchecked_return_type = "ToneParams")]
pub fn neutral_tone() -> Result<JsValue, JsValue> {
    to_js(&ToneParams::NEUTRAL)
}

/// Neutral `ColorParams` (`saturation: 1.0`, wheels neutral).
#[wasm_bindgen(js_name = neutralColor, unchecked_return_type = "ColorParams")]
pub fn neutral_color() -> Result<JsValue, JsValue> {
    to_js(&ColorParams::NEUTRAL)
}

/// Neutral `ColorWheel` (`saturation: 1.0`, puck centred).
#[wasm_bindgen(js_name = neutralColorWheel, unchecked_return_type = "ColorWheel")]
pub fn neutral_color_wheel() -> Result<JsValue, JsValue> {
    to_js(&ColorWheel::NEUTRAL)
}

#[derive(Serialize)]
struct LayerSummary {
    id: u64,
    kind: LayerKind,
    name: Option<String>,
    visible: bool,
    opacity: f32,
    has_mask: bool,
}

#[derive(Deserialize)]
struct RegionInput {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Deserialize, Default)]
struct RenderOptions {
    width: Option<u32>,
    height: Option<u32>,
    region: Option<RegionInput>,
    #[serde(default)]
    ignore_frame: bool,
    #[serde(default)]
    hide_adjustments: bool,
}

/// A non-destructive photo editing document holding a base image, layer stack,
/// masks, and undo/redo history.
#[wasm_bindgen]
pub struct ShadeDocument {
    doc: Document,
    sources: HashMap<TextureId, FloatImage>,
    width: u32,
    height: u32,
}

#[wasm_bindgen]
impl ShadeDocument {
    /// Create a document by decoding encoded image bytes (JPEG, PNG, TIFF,
    /// WebP, EXR, or camera RAW) into the ACEScct working space.
    #[wasm_bindgen(js_name = fromImageBytes)]
    pub fn from_image_bytes(
        bytes: &[u8],
        file_name: Option<String>,
    ) -> Result<ShadeDocument, JsValue> {
        let (image, _info) =
            load_image_bytes_f32_with_info(bytes, file_name.as_deref()).map_err(js_err)?;
        let (width, height) = (image.width, image.height);
        let doc = Document::with_base_image(BASE_TEXTURE_ID, width, height);
        let sources = HashMap::from([(BASE_TEXTURE_ID, image)]);
        Ok(Self {
            doc,
            sources,
            width,
            height,
        })
    }

    /// Create a document from 8-bit sRGB RGBA pixels (e.g. Canvas `ImageData.data`).
    #[wasm_bindgen(js_name = fromRgba8)]
    pub fn from_rgba8(
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<ShadeDocument, JsValue> {
        let image = FloatImage::from_srgb8_rgba(width, height, rgba).map_err(js_err)?;
        let doc = Document::with_base_image(BASE_TEXTURE_ID, width, height);
        let sources = HashMap::from([(BASE_TEXTURE_ID, image)]);
        Ok(Self {
            doc,
            sources,
            width,
            height,
        })
    }

    /// Base image width in pixels.
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Base image height in pixels.
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Apply a typed `Edit` to the document. Returns the created `LayerId` when
    /// the edit adds a layer or group, otherwise `undefined`.
    pub fn apply(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "Edit")] edit: JsValue,
    ) -> Result<Option<f64>, JsValue> {
        let edit: Edit = from_js(edit)?;
        let id = self.doc.apply(edit).map_err(js_err)?;
        Ok(id.map(|layer_id| layer_id.0 as f64))
    }

    /// Record an undo checkpoint (rapid edits within the merge window coalesce).
    pub fn record(&mut self) {
        self.doc.record(js_sys::Date::now());
    }

    /// Record a discrete undo step that will not merge with adjacent edits.
    #[wasm_bindgen(js_name = recordStep)]
    pub fn record_step(&mut self) {
        self.doc.record_step(js_sys::Date::now());
    }

    /// Undo the last recorded edit. Returns `true` if the document changed.
    pub fn undo(&mut self) -> bool {
        self.doc.undo()
    }

    /// Redo the last undone edit. Returns `true` if the document changed.
    pub fn redo(&mut self) -> bool {
        self.doc.redo()
    }

    /// Whether an undo step is available.
    #[wasm_bindgen(js_name = canUndo)]
    pub fn can_undo(&self) -> bool {
        self.doc.can_undo()
    }

    /// Whether a redo step is available.
    #[wasm_bindgen(js_name = canRedo)]
    pub fn can_redo(&self) -> bool {
        self.doc.can_redo()
    }

    /// List layers in bottom-to-top render order.
    #[wasm_bindgen(unchecked_return_type = "LayerSummary[]")]
    pub fn layers(&self) -> Result<JsValue, JsValue> {
        let list: Vec<LayerSummary> = self
            .doc
            .stack()
            .layers()
            .iter()
            .map(|entry| LayerSummary {
                id: entry.id.0,
                kind: LayerKind::of(&entry.layer),
                name: entry.name.clone(),
                visible: entry.visible,
                opacity: entry.opacity,
                has_mask: entry.mask.is_some(),
            })
            .collect();
        to_js(&list)
    }

    /// Export all non-destructive edits as versioned `EditData` JSON.
    #[wasm_bindgen(js_name = exportEditsJson)]
    pub fn export_edits_json(&self) -> Result<String, JsValue> {
        serde_json::to_string_pretty(&self.doc.edit_data()).map_err(js_err)
    }

    /// Replace the document's edits from `EditData` JSON. Returns any per-layer
    /// mask restore warnings.
    #[wasm_bindgen(js_name = importEditsJson)]
    pub fn import_edits_json(&mut self, json: &str) -> Result<Vec<String>, JsValue> {
        let data = EditData::parse(json).map_err(js_err)?;
        let warnings = self.doc.replace_edits(data).map_err(js_err)?;
        Ok(warnings.into_iter().map(|w| w.to_string()).collect())
    }

    /// Export the current edit stack as a reusable `Preset` JSON string.
    #[wasm_bindgen(js_name = exportPresetJson)]
    pub fn export_preset_json(&self) -> Result<String, JsValue> {
        let preset = Preset::from_edit_data(self.doc.edit_data());
        serde_json::to_string_pretty(&preset).map_err(js_err)
    }

    /// Apply a `Preset` JSON string (replaces adjustment/overlay layers while
    /// keeping the document's crop frame and background).
    #[wasm_bindgen(js_name = applyPresetJson)]
    pub fn apply_preset_json(&mut self, json: &str) -> Result<Vec<String>, JsValue> {
        let preset = Preset::parse(json).map_err(js_err)?;
        let warnings = self.doc.apply_preset(preset).map_err(js_err)?;
        Ok(warnings.into_iter().map(|w| w.to_string()).collect())
    }
}

/// WebGPU photo renderer for [`ShadeDocument`]s.
#[wasm_bindgen]
pub struct ShadeRenderer {
    inner: Renderer,
}

#[wasm_bindgen]
impl ShadeRenderer {
    /// Initialize a WebGPU renderer (`navigator.gpu` required).
    pub async fn create() -> Result<ShadeRenderer, JsValue> {
        let inner = Renderer::new().await.map_err(js_err)?;
        Ok(Self { inner })
    }

    /// Render `doc` to sRGB RGBA8 pixels ready for `ImageData` / `<canvas>`.
    #[wasm_bindgen(unchecked_return_type = "RenderedFrame")]
    pub async fn render(
        &self,
        doc: &ShadeDocument,
        #[wasm_bindgen(unchecked_param_type = "RenderOptions | undefined")]
        options: JsValue,
    ) -> Result<JsValue, JsValue> {
        let opts: RenderOptions = if options.is_undefined() || options.is_null() {
            RenderOptions::default()
        } else {
            from_js(options)?
        };

        let mut stack = doc.doc.stack().clone();
        if opts.ignore_frame {
            stack = stack.without_frame();
        }
        if opts.hide_adjustments {
            stack = stack.with_adjustments_hidden();
        }

        let target_w = opts.width.unwrap_or(doc.width);
        let target_h = opts.height.unwrap_or(doc.height);
        let request = RenderRequest {
            region: opts.region.map(|r| Region {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
            }),
            width: target_w,
            height: target_h,
            ..RenderRequest::full(doc.width, doc.height)
        };

        let output = self
            .inner
            .render(&stack, &doc.sources, &request)
            .await
            .map_err(js_err)?;

        let frame = Object::new();
        Reflect::set(&frame, &"pixels".into(), &Uint8Array::from(&output.pixels[..]))?;
        Reflect::set(&frame, &"width".into(), &target_w.into())?;
        Reflect::set(&frame, &"height".into(), &target_h.into())?;
        Ok(frame.into())
    }

    /// Release cached GPU textures and pooled work buffers.
    #[wasm_bindgen(js_name = trimMemory)]
    pub fn trim_memory(&self) {
        self.inner.trim_memory();
    }
}
