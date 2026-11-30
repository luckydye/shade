//! Inspector data: which layer the inspector shows, its optimistic edits
//! (curves, HSL wheel, white balance pick, artboard background), image
//! details, and the histogram / vectorscope derived from the whole-frame
//! backdrop render (so they do not change when panning or zooming).
//! Nothing in here renders.

use std::sync::{Arc, OnceLock};

use gpui::{Context, ImageId, RenderImage, SharedString};
use image::{Frame, RgbaImage};
use shade_app::editor::{AdjustmentValues, EditParams, SetArtboardBackgroundParams};
use shade_lib::LayerId;
use shade_lib::curve::{
    build_luminance_histogram, ControlPoint, LuminanceHistogram,
    DEFAULT_HISTOGRAM_BIN_COUNT,
};
use crate::canvas_math::scope::{
    build_vectorscope, hsl_to_wheel_point, hue_to_rgb, wheel_point_to_hsl,
    white_balance_correction, WheelGeometry, WheelPoint, DEFAULT_SCOPE_SAMPLE_BUDGET,
    DEFAULT_SCOPE_SIZE, HSL_WHEEL_BASE_ANGLES,
};
use crate::canvas_math::types::Point;

use crate::adjustments::{
    op_params, AdjustmentField, AdjustmentOp, ColorZone, CurveKind, HslChannel,
};
use crate::store::{display_name, Store};

/// Side of the HSL wheel element in logical pixels.
pub const WHEEL_SIZE: f64 = 288.0;
/// Side of the lift / gamma / gain wheel disk in logical pixels.
pub const COLOR_WHEEL_SIZE: f64 = 232.0;
/// Device pixels per logical pixel of the baked wheel bitmap.
pub const WHEEL_BITMAP_SCALE: f64 = 2.0;
/// Pixels sampled from the backdrop for histogram and vectorscope.
pub const SCOPE_SAMPLE_BUDGET: usize = 160_000;

impl Store {
    /// Layer the inspector shows: the selected one.
    pub fn inspected_layer(&self) -> Option<usize> {
        self.selected_index()
    }

    /// With a stack but no selection (just opened, or the selected layer was
    /// deleted), select the topmost adjustment layer, else the top layer, so
    /// the layers panel and the inspector always show the same layer.
    pub fn select_default_layer(&mut self) {
        let Some(stack) = self.stack.as_ref() else {
            return;
        };
        if self.selected_index().is_some() {
            return;
        }
        self.selected_layer = stack
            .layers
            .iter()
            .rev()
            .find(|layer| layer.kind == shade_app::editor::LayerKind::Adjustment)
            .or(stack.layers.last())
            .map(|layer| layer.id);
    }

    /// Mutate the inspected adjustment layer's values in place (optimistic)
    /// and queue the edit `mutate` returns.
    pub fn edit_adjustment(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut AdjustmentValues, LayerId) -> EditParams,
    ) {
        let Some((layer_idx, _)) = self.adjustment_layer() else {
            return;
        };
        let layer = self.layer_id_at(layer_idx);
        let values = self
            .stack
            .as_mut()
            .expect("adjustment layer implies a stack")
            .layers[layer_idx]
            .adjustments
            .as_mut()
            .expect("adjustment layer has values");
        let params = mutate(values, layer);
        self.queue_edit(move |st| st.apply_edit(params));
        cx.notify();
    }

    pub fn set_curve(
        &mut self,
        kind: CurveKind,
        points: Vec<ControlPoint>,
        cx: &mut Context<Self>,
    ) {
        self.edit_adjustment(cx, |values, idx| kind.apply(values, &points, idx));
    }

    /// Move the HSL wheel handle of `channel` (hue + saturation in one edit).
    pub fn set_hsl_wheel_point(
        &mut self,
        channel: HslChannel,
        point: WheelPoint,
        cx: &mut Context<Self>,
    ) {
        let (hue, sat) =
            wheel_point_to_hsl(HSL_WHEEL_BASE_ANGLES[channel.index()], point);
        self.edit_adjustment(cx, |values, idx| {
            AdjustmentField::HslHue(channel).set(values, hue as f32);
            AdjustmentField::HslSat(channel).set(values, sat as f32);
            op_params(values, AdjustmentOp::Hsl, idx)
        });
    }

    /// Move the puck of `zone`'s color wheel to vectorscope `(x, y)`, kept
    /// inside the unit disk.
    pub fn set_wheel_puck(
        &mut self,
        zone: ColorZone,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        let scale = 1.0 / x.hypot(y).max(1.0);
        self.edit_adjustment(cx, |values, idx| {
            AdjustmentField::WheelX(zone).set(values, x * scale);
            AdjustmentField::WheelY(zone).set(values, y * scale);
            op_params(values, AdjustmentOp::Color, idx)
        });
    }

    /// Reset `zone`'s color wheel (puck, exposure and saturation) in one edit.
    pub fn reset_wheel(&mut self, zone: ColorZone, cx: &mut Context<Self>) {
        self.edit_adjustment(cx, |values, idx| {
            for field in zone.fields() {
                field.set(values, field.default_value());
            }
            op_params(values, AdjustmentOp::Color, idx)
        });
    }

    pub fn toggle_white_balance_picker(&mut self, cx: &mut Context<Self>) {
        let Some((idx, _)) = self.adjustment_layer() else {
            return;
        };
        self.white_balance_picker =
            (self.white_balance_picker != Some(idx)).then_some(idx);
        cx.notify();
    }

    /// Viewport click while the white balance picker is armed: neutralize the
    /// preview color under viewport-local `position`.
    pub fn pick_white_balance(&mut self, position: Point, cx: &mut Context<Self>) {
        let layer_idx = self
            .white_balance_picker
            .take()
            .expect("white balance picker is armed");
        cx.notify();
        let Some(rgb) = self.sample_preview(position) else {
            return;
        };
        let layer = self.layer_id_at(layer_idx);
        let Some(values) = self
            .stack
            .as_mut()
            .and_then(|stack| stack.layers.get_mut(layer_idx))
            .and_then(|layer| layer.adjustments.as_mut())
        else {
            return;
        };
        let (temperature, tint) = white_balance_correction(rgb, false);
        for (field, delta) in [
            (AdjustmentField::Temperature, temperature),
            (AdjustmentField::Tint, tint),
        ] {
            field.set(values, field.value(values) + delta as f32);
        }
        let params = op_params(values, AdjustmentOp::Color, layer);
        self.queue(move |app| async move { app.edit(|st| st.apply_edit(params)).await });
    }

    /// Display color (0..=1) of the preview pixel under viewport-local
    /// `position` (sRGB).
    pub fn sample_preview(&self, position: Point) -> Option<[f64; 3]> {
        let preview = self.preview.as_ref()?;
        let rect = self.overlay_view()?.rect_to_screen(preview.region);
        let fx = (position.x - rect.x) / rect.width;
        let fy = (position.y - rect.y) / rect.height;
        if !(0.0..1.0).contains(&fx) || !(0.0..1.0).contains(&fy) {
            return None;
        }
        let size = preview.image.size(0);
        let (width, height) = (size.width.0 as usize, size.height.0 as usize);
        let x = ((fx * width as f64) as usize).min(width - 1);
        let y = ((fy * height as f64) as usize).min(height - 1);
        let bytes = preview.image.as_bytes(0).expect("preview has one frame");
        let bgra = &bytes[(y * width + x) * 4..][..4];
        Some([bgra[2], bgra[1], bgra[0]].map(|c| f64::from(c) / 255.0))
    }

    /// Artboard background; `None` is transparent.
    pub fn set_background(&mut self, color: Option<[f32; 4]>, cx: &mut Context<Self>) {
        let Some(stack) = self.stack.as_mut() else {
            return;
        };
        if stack.background_color == color {
            return;
        }
        stack.background_color = color;
        self.queue(move |app| async move {
            app.edit(|st| {
                st.set_artboard_background(SetArtboardBackgroundParams { color })
            })
            .await
        });
        cx.notify();
    }

    /// `(label, value)` rows of the "Image" panel.
    pub fn image_details(&self) -> Vec<(&'static str, SharedString)> {
        let Some(document) = &self.document else {
            return Vec::new();
        };
        let info = &document.info;
        let library_image = self.open_image_index().map(|idx| &self.images[idx]);
        let path = document.source_name.as_deref();
        [
            ("Filename", path.map(|p| display_name(p).to_string())),
            (
                "Date",
                library_image
                    .and_then(|i| i.modified_at)
                    .map(format_timestamp_ms),
            ),
            ("Location", path.map(str::to_string)),
            ("Source", path.map(|_| "Disk".to_string())),
            (
                "Dimensions",
                Some(format!("{} × {}", info.canvas_width, info.canvas_height)),
            ),
            ("Bit Depth", Some(info.source_bit_depth.clone())),
            (
                "Color Space",
                self.preview.as_ref().map(|_| "srgb".to_string()),
            ),
            ("Fingerprint", info.fingerprint.clone()),
            (
                "Rating",
                library_image
                    .and_then(|i| i.rating)
                    .map(|r| format!("{r} / 5")),
            ),
        ]
        .into_iter()
        .filter_map(|(label, value)| {
            Some((label, value.filter(|v| !v.is_empty())?.into()))
        })
        .collect()
    }
}

/// `YYYY-MM-DD HH:MM UTC` of a unix timestamp in milliseconds.
pub fn format_timestamp_ms(ms: u64) -> String {
    let secs = ms / 1000;
    let days = (secs / 86_400) as i64;
    let (hour, minute) = (secs % 86_400 / 3600, secs % 3600 / 60);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// HSL wheel handles of `values` (red, green, blue).
pub fn hsl_wheel_points(values: &AdjustmentValues) -> [WheelPoint; 3] {
    HslChannel::ALL.map(|channel| {
        hsl_to_wheel_point(
            HSL_WHEEL_BASE_ANGLES[channel.index()],
            f64::from(AdjustmentField::HslHue(channel).value(values)),
            f64::from(AdjustmentField::HslSat(channel).value(values)),
        )
    })
}

/// Histogram and vectorscope of one whole-frame render.
pub struct PreviewScopes {
    /// The image they were computed from.
    pub source: ImageId,
    pub histogram: LuminanceHistogram,
    /// Wheel background, vectorscope and hue ring, baked for `WHEEL_SIZE`;
    /// only built while the wheel is shown.
    pub wheel: Option<Arc<RenderImage>>,
}

impl PreviewScopes {
    /// Scopes of `image`; per-pixel work, so run it off the UI thread.
    pub fn new(image: &RenderImage, with_wheel: bool) -> Self {
        let size = image.size(0);
        let (width, height) = (size.width.0 as usize, size.height.0 as usize);
        let bgra = image.as_bytes(0).expect("preview has one frame");
        let (sw, sh, rgba) = downsample_bgra(width, height, bgra, SCOPE_SAMPLE_BUDGET);
        let histogram = build_luminance_histogram(
            sw,
            sh,
            &rgba,
            255.0,
            DEFAULT_HISTOGRAM_BIN_COUNT,
            sw * sh,
        );
        let wheel = with_wheel.then(|| {
            let scope = build_vectorscope(
                sw,
                sh,
                &rgba,
                DEFAULT_SCOPE_SIZE,
                DEFAULT_SCOPE_SAMPLE_BUDGET,
            );
            bake_wheel(&scope, DEFAULT_SCOPE_SIZE)
        });
        Self {
            source: image.id,
            histogram,
            wheel,
        }
    }
}

/// Strided RGBA8 copy of a BGRA8 image with at most ~`budget` pixels.
pub fn downsample_bgra(
    width: usize,
    height: usize,
    bgra: &[u8],
    budget: usize,
) -> (usize, usize, Vec<u8>) {
    let step = (((width * height) as f64 / budget as f64).sqrt().ceil() as usize).max(1);
    let (sw, sh) = (width.div_ceil(step), height.div_ceil(step));
    let mut rgba = Vec::with_capacity(sw * sh * 4);
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let p = &bgra[(y * width + x) * 4..][..4];
            rgba.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    (sw, sh, rgba)
}

/// Background disk and hue ring of the wheel bitmap (BGRA8), baked once.
pub fn wheel_base() -> &'static (usize, Vec<u8>) {
    static BASE: OnceLock<(usize, Vec<u8>)> = OnceLock::new();
    BASE.get_or_init(|| bake_wheel_base(WHEEL_SIZE, 0.0))
}

/// Color wheel disk: hue ring plus a hue field fading in towards the rim.
pub fn color_wheel_image() -> Arc<RenderImage> {
    static IMAGE: OnceLock<Arc<RenderImage>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let (size, pixels) = bake_wheel_base(COLOR_WHEEL_SIZE, 0.22);
            let buffer = RgbaImage::from_raw(size as u32, size as u32, pixels)
                .expect("wheel bitmap size matches its pixels");
            Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(buffer)]))
        })
        .clone()
}

/// Dark disk with the hue ring for a wheel of `side` logical pixels (BGRA8);
/// inside the scope disk the hue blends in by `interior_tint` × radius.
pub fn bake_wheel_base(side: f64, interior_tint: f64) -> (usize, Vec<u8>) {
    let size = (side * WHEEL_BITMAP_SCALE) as usize;
    let g = WheelGeometry::new(side);
    // Nearest scope hue per ring angle slot (`hueByAngle`).
    let slots: Vec<[f64; 3]> = (0..1440)
        .map(|slot| {
            let angle = slot as f64 / 1440.0 * std::f64::consts::TAU;
            let hue = crate::canvas_math::scope::nearest_scope_hue(angle.cos(), angle.sin());
            hue_to_rgb(hue)
        })
        .collect();
    let mut pixels = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f64 + 0.5) / WHEEL_BITMAP_SCALE - g.center;
            let dy = (y as f64 + 0.5) / WHEEL_BITMAP_SCALE - g.center;
            let distance = dx.hypot(dy);
            if distance > g.ring_outer {
                continue;
            }
            let dark = 5.0 / 255.0;
            let angle = dy.atan2(dx).rem_euclid(std::f64::consts::TAU);
            let hue =
                slots[((angle / std::f64::consts::TAU * 1440.0) as usize).min(1439)];
            let mix = if distance >= g.ring_inner {
                0.75
            } else {
                interior_tint * (distance / g.scope_radius).min(1.0)
            };
            let rgb = hue.map(|h| dark + (h - dark) * mix);
            let pixel = &mut pixels[(y * size + x) * 4..][..4];
            pixel.copy_from_slice(&[
                (rgb[2] * 255.0) as u8,
                (rgb[1] * 255.0) as u8,
                (rgb[0] * 255.0) as u8,
                255,
            ]);
        }
    }
    (size, pixels)
}

/// Wheel bitmap with the `scope_size`² RGBA vectorscope blended into the
/// scope disk.
pub fn bake_wheel(scope: &[u8], scope_size: usize) -> Arc<RenderImage> {
    let (size, base) = wheel_base();
    let size = *size;
    let mut pixels = base.clone();
    let g = WheelGeometry::new(WHEEL_SIZE);
    for y in 0..size {
        for x in 0..size {
            let lx = (x as f64 + 0.5) / WHEEL_BITMAP_SCALE;
            let ly = (y as f64 + 0.5) / WHEEL_BITMAP_SCALE;
            let (dx, dy) = (lx - g.center, ly - g.center);
            if dx.hypot(dy) > g.scope_radius {
                continue;
            }
            let u = (dx / g.scope_radius * 0.5 + 0.5) * scope_size as f64;
            let v = (dy / g.scope_radius * 0.5 + 0.5) * scope_size as f64;
            let sx = (u as usize).min(scope_size - 1);
            let sy = (v as usize).min(scope_size - 1);
            let src = &scope[(sy * scope_size + sx) * 4..][..4];
            let alpha = f32::from(src[3]) / 255.0;
            let dst = &mut pixels[(y * size + x) * 4..][..4];
            for (d, s) in [(0, 2), (1, 1), (2, 0)] {
                dst[d] =
                    (f32::from(dst[d]) * (1.0 - alpha) + f32::from(src[s]) * alpha) as u8;
            }
        }
    }
    let buffer = RgbaImage::from_raw(size as u32, size as u32, pixels)
        .expect("wheel bitmap size matches its pixels");
    Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(buffer)]))
}
