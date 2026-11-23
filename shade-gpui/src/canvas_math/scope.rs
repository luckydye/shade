//! Vectorscope / HSL hue wheel math from `ColorWheel.tsx` and the white
//! balance picker correction from `utils/color.ts`.
//!
//! Scope space: Rec.709 Cb (x, right) / -Cr (y, down), normalized so the
//! primaries land near the unit circle.

use shade_lib::curve::clamp;

pub const MAX_CHROMA: f64 = 0.596;
pub const DEFAULT_SCOPE_SIZE: usize = 288;
pub const DEFAULT_SCOPE_SAMPLE_BUDGET: usize = 70_000;
pub const SKIN_TONE_HUE: f64 = 25.0;
/// Hue wheel base angle of the HSL red / green / blue handles.
pub const HSL_WHEEL_BASE_ANGLES: [f64; 3] = [0.0, 120.0, 240.0];
/// `(label, display color, rgb)` of the scope target boxes.
pub const SCOPE_TARGETS: [(&str, u32, [f64; 3]); 6] = [
    ("R", 0xff5a5a, [1.0, 0.0, 0.0]),
    ("M", 0xff5cff, [1.0, 0.0, 1.0]),
    ("B", 0x5b8dff, [0.0, 0.0, 1.0]),
    ("C", 0x49d8ff, [0.0, 1.0, 1.0]),
    ("G", 0x58d36a, [0.0, 1.0, 0.0]),
    ("Y", 0xffd84d, [1.0, 1.0, 0.0]),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScopeVector {
    pub x: f64,
    pub y: f64,
}

/// A wheel handle: hue `angle` in degrees, `radius` in [0, 2] (1 = neutral).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelPoint {
    pub angle: f64,
    pub radius: f64,
}

pub fn wrap_degrees(value: f64) -> f64 {
    value.rem_euclid(360.0)
}

pub fn shortest_angle_delta(from: f64, to: f64) -> f64 {
    let delta = wrap_degrees(to - from);
    if delta > 180.0 {
        delta - 360.0
    } else {
        delta
    }
}

/// Fully saturated RGB of a hue in degrees.
pub fn hue_to_rgb(degree: f64) -> [f64; 3] {
    let hue = wrap_degrees(degree) / 60.0;
    let x = 1.0 - ((hue % 2.0) - 1.0).abs();
    match hue as u32 {
        0 => [1.0, x, 0.0],
        1 => [x, 1.0, 0.0],
        2 => [0.0, 1.0, x],
        3 => [0.0, x, 1.0],
        4 => [x, 0.0, 1.0],
        _ => [1.0, 0.0, x],
    }
}

pub fn rgb_to_scope_vector(r: f64, g: f64, b: f64) -> ScopeVector {
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let cb = (b - luma) / 1.8556;
    let cr = (r - luma) / 1.5748;
    ScopeVector {
        x: cb / MAX_CHROMA,
        y: -cr / MAX_CHROMA,
    }
}

pub fn hue_to_scope_vector(degree: f64) -> ScopeVector {
    let [r, g, b] = hue_to_rgb(degree);
    rgb_to_scope_vector(r, g, b)
}

pub fn hue_to_scope_unit_vector(degree: f64) -> ScopeVector {
    let vector = hue_to_scope_vector(degree);
    let length = vector.x.hypot(vector.y);
    assert!(length > 0.0, "hue scope vector must not be zero");
    ScopeVector {
        x: vector.x / length,
        y: vector.y / length,
    }
}

/// Whole-degree hue whose scope direction is closest to `(dx, dy)`.
pub fn nearest_scope_hue(dx: f64, dy: f64) -> f64 {
    let length = dx.hypot(dy);
    if length <= 0.0 {
        return 0.0;
    }
    let (nx, ny) = (dx / length, dy / length);
    (0..360)
        .map(|degree| {
            let unit = hue_to_scope_unit_vector(f64::from(degree));
            (degree, (unit.x - nx).powi(2) + (unit.y - ny).powi(2))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(degree, _)| f64::from(degree))
        .expect("360 candidate hues")
}

/// Wheel geometry for a square scope of `size` px (matches `VectorScope`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelGeometry {
    pub center: f64,
    pub ring_inner: f64,
    pub ring_outer: f64,
    pub scope_radius: f64,
    pub zero_ring: f64,
}

pub const SCOPE_MARGIN: f64 = 2.0;
pub const HUE_RING_WIDTH: f64 = 10.0;

impl WheelGeometry {
    pub fn new(size: f64) -> Self {
        let ring_outer = size / 2.0 - SCOPE_MARGIN;
        let ring_inner = ring_outer - HUE_RING_WIDTH;
        let scope_radius = ring_inner - 4.0;
        Self {
            center: size / 2.0,
            ring_inner,
            ring_outer,
            scope_radius,
            zero_ring: scope_radius * 0.14,
        }
    }

    pub fn radius_to_px(&self, radius: f64) -> f64 {
        self.zero_ring + (radius / 2.0) * (self.scope_radius - self.zero_ring)
    }

    pub fn px_to_radius(&self, distance: f64) -> f64 {
        clamp(
            ((distance - self.zero_ring) / (self.scope_radius - self.zero_ring)) * 2.0,
            0.0,
            2.0,
        )
    }

    /// Local position of a wheel point.
    pub fn point_position(&self, point: WheelPoint) -> ScopeVector {
        let unit = hue_to_scope_unit_vector(point.angle);
        let radius = self.radius_to_px(point.radius);
        ScopeVector {
            x: self.center + radius * unit.x,
            y: self.center + radius * unit.y,
        }
    }

    /// Wheel point under a local position.
    pub fn point_at(&self, x: f64, y: f64) -> WheelPoint {
        let (dx, dy) = (x - self.center, y - self.center);
        WheelPoint {
            angle: nearest_scope_hue(dx, dy),
            radius: self.px_to_radius(dx.hypot(dy)),
        }
    }
}

/// Periodic Catmull-Rom radius per whole degree through the wheel points.
pub fn build_wheel_lut(points: &[WheelPoint]) -> [f64; 360] {
    match points.len() {
        0 => return [1.0; 360],
        1 => return [points[0].radius; 360],
        _ => {}
    }
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.angle.total_cmp(&b.angle));
    let count = sorted.len();
    std::array::from_fn(|degree| {
        let degree = degree as f64;
        let segment = (0..count)
            .find(|&index| {
                let next = (index + 1) % count;
                let start = sorted[index].angle;
                let end = sorted[next].angle + if next == 0 { 360.0 } else { 0.0 };
                let sample = if degree < start { degree + 360.0 } else { degree };
                sample >= start && sample < end
            })
            .unwrap_or(count - 1);
        let i1 = (segment + 1) % count;
        let prev = (segment + count - 1) % count;
        let next = (i1 + 1) % count;
        let start = sorted[segment].angle;
        let mut end = sorted[i1].angle;
        if end <= start {
            end += 360.0;
        }
        let sample = if degree < start { degree + 360.0 } else { degree };
        let span = end - start;
        let t = if span > 0.0 { (sample - start) / span } else { 0.0 };
        let wrap = |span: f64| if span <= 0.0 { span + 360.0 } else { span };
        let prev_span = wrap(start - sorted[prev].angle);
        let next_span = wrap(sorted[next].angle - end);
        let (r0, r1) = (sorted[segment].radius, sorted[i1].radius);
        let m0 = (r1 - sorted[prev].radius) / (span + prev_span) * span;
        let m1 = (sorted[next].radius - r0) / (next_span + span) * span;
        let (t2, t3) = (t * t, t * t * t);
        clamp(
            (2.0 * t3 - 3.0 * t2 + 1.0) * r0
                + (t3 - 2.0 * t2 + t) * m0
                + (-2.0 * t3 + 3.0 * t2) * r1
                + (t3 - t2) * m1,
            0.0,
            2.0,
        )
    })
}

/// HSL `(hue, sat)` of one channel as a wheel point around `base_angle`.
pub fn hsl_to_wheel_point(base_angle: f64, hue: f64, sat: f64) -> WheelPoint {
    WheelPoint {
        angle: wrap_degrees(base_angle + hue * 180.0),
        radius: clamp(sat + 1.0, 0.0, 2.0),
    }
}

/// Inverse of [`hsl_to_wheel_point`]: `(hue, sat)` in [-1, 1].
pub fn wheel_point_to_hsl(base_angle: f64, point: WheelPoint) -> (f64, f64) {
    (
        clamp(shortest_angle_delta(base_angle, point.angle) / 180.0, -1.0, 1.0),
        clamp(point.radius - 1.0, -1.0, 1.0),
    )
}

/// Vectorscope density image (`size`×`size` RGBA8, straight alpha) of strided
/// samples of an RGBA8 image.
pub fn build_vectorscope(
    width: usize,
    height: usize,
    rgba: &[u8],
    size: usize,
    sample_budget: usize,
) -> Vec<u8> {
    assert!(size > 0, "vectorscope size must be greater than zero");
    assert!(sample_budget > 0, "vectorscope sample budget must be greater than zero");
    assert!(rgba.len() >= width * height * 4, "vectorscope pixel data is too short");
    let mut output = vec![0u8; size * size * 4];
    if width == 0 || height == 0 {
        return output;
    }
    // weight, r, g, b per scope pixel
    let mut acc = vec![[0f32; 4]; size * size];
    let step = (((width * height) as f64 / sample_budget as f64).sqrt().ceil() as usize).max(1);
    let last = (size - 1) as f64;
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let offset = (y * width + x) * 4;
            let alpha = f64::from(rgba[offset + 3]) / 255.0;
            if alpha <= 0.0 {
                continue;
            }
            let [r, g, b] = [0, 1, 2].map(|c| f64::from(rgba[offset + c]) / 255.0);
            let vector = rgb_to_scope_vector(r, g, b);
            let chroma = clamp(vector.x.hypot(vector.y) * 1.35, 0.0, 1.0);
            let display = [r, g, b].map(|c| (1.0 + (c - 1.0) * chroma) as f32);
            let px = clamp((vector.x * 0.5 + 0.5) * last, 0.0, last);
            let py = clamp((vector.y * 0.5 + 0.5) * last, 0.0, last);
            let (x0, y0) = (px.floor() as usize, py.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(size - 1), (y0 + 1).min(size - 1));
            let (tx, ty) = (px - x0 as f64, py - y0 as f64);
            for (sx, sy, weight) in [
                (x0, y0, (1.0 - tx) * (1.0 - ty)),
                (x1, y0, tx * (1.0 - ty)),
                (x0, y1, (1.0 - tx) * ty),
                (x1, y1, tx * ty),
            ] {
                let weight = (weight * alpha) as f32;
                if weight <= 0.0 {
                    continue;
                }
                let cell = &mut acc[sy * size + sx];
                cell[0] += weight;
                cell[1] += display[0] * weight;
                cell[2] += display[1] * weight;
                cell[3] += display[2] * weight;
            }
        }
    }
    let peak = acc.iter().map(|cell| cell[0]).fold(0.0, f32::max);
    if peak <= 0.0 {
        return output;
    }
    let peak_log = peak.ln_1p();
    for (index, cell) in acc.iter().enumerate() {
        let weight = cell[0];
        if weight <= 0.0 {
            continue;
        }
        let intensity = (weight.ln_1p() / peak_log).sqrt();
        let pixel = &mut output[index * 4..index * 4 + 4];
        for c in 0..3 {
            pixel[c] = ((cell[c + 1] / weight * intensity).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        pixel[3] = ((intensity * 1.8).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    output
}

const LINEAR_SRGB_TO_AP1: [[f64; 3]; 3] = [
    [0.6130974, 0.3395229, 0.0473796],
    [0.0701442, 0.9163569, 0.0134989],
    [0.0205687, 0.1095698, 0.8698615],
];

const DISPLAY_P3_TO_LINEAR_SRGB: [[f64; 3]; 3] = [
    [1.2249, -0.2247, 0.0],
    [-0.042, 1.0419, 0.0],
    [-0.0197, -0.0786, 1.0983],
];

fn apply_matrix(matrix: &[[f64; 3]; 3], rgb: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2])
}

fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// `(temperature, tint)` deltas that neutralize a sampled display color
/// (sRGB-encoded channels in [0, 1], Display P3 primaries if `display_p3`).
pub fn white_balance_correction(rgb: [f64; 3], display_p3: bool) -> (f64, f64) {
    let linear = rgb.map(srgb_to_linear);
    let linear = if display_p3 {
        apply_matrix(&DISPLAY_P3_TO_LINEAR_SRGB, linear)
    } else {
        linear
    };
    let floor = 1.0f64 / 65536.0;
    let [log_red, log_green, log_blue] =
        apply_matrix(&LINEAR_SRGB_TO_AP1, linear).map(|v| v.max(floor).log2());
    let temperature = clamp(log_blue - log_red, -1.0, 1.0);
    let balanced_red = log_red + temperature * 0.5;
    let balanced_blue = log_blue - temperature * 0.5;
    let magenta_green_base = (balanced_red + balanced_blue) * 0.5;
    let tint = clamp((log_green - magenta_green_base) / 0.375, -1.0, 1.0);
    (temperature, tint)
}
