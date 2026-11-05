//! Tone / LS curve math from `curve-utils.ts`: control point normalization,
//! monotone cubic Hermite 256-entry LUTs, LUT sampling and luminance histograms.

use crate::js_round;
use serde::{Deserialize, Serialize};

pub const CURVE_SAMPLE_INDICES: [usize; 3] = [64, 128, 192];
pub const CURVE_MIN_X: f64 = 0.0;
pub const CURVE_MAX_X: f64 = 255.0;
pub const HISTOGRAM_SCALE_CLIP_PERCENTILE: f64 = 0.95;
pub const HISTOGRAM_SCALE_CLIP_MIN_BINS: usize = 8;
pub const HISTOGRAM_CLIPPING_EPSILON: f64 = 1.0 / 255.0;
pub const DEFAULT_HISTOGRAM_SAMPLE_BUDGET: usize = 160_000;
pub const DEFAULT_HISTOGRAM_BIN_COUNT: usize = 64;
/// `(key, label, value)`
pub const TONE_THRESHOLD_BOUNDARIES: [(&str, &str, f64); 3] = [
    ("shadows", "Shadows", 0.25),
    ("midtones", "Midtones", 0.5),
    ("highlights", "Highlights", 0.75),
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ControlPoint {
    pub x: f64,
    pub y: f64,
}

/// `Tone`: y in [0, 1], implicit left endpoint y = 0 (identity LUT `x / 255`).
/// `Ls`: y in [0, 2], implicit left endpoint y = 1 (identity LUT all 1.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CurveRange {
    Tone,
    Ls,
}

impl CurveRange {
    pub fn max_y(self) -> f64 {
        match self {
            Self::Tone => 1.0,
            Self::Ls => 2.0,
        }
    }

    pub fn left_default_y(self) -> f64 {
        match self {
            Self::Tone => 0.0,
            Self::Ls => 1.0,
        }
    }

    pub fn identity_lut(self) -> [f64; 256] {
        match self {
            Self::Tone => std::array::from_fn(|i| i as f64 / 255.0),
            Self::Ls => [1.0; 256],
        }
    }
}

pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

pub fn normalize_point(point: ControlPoint, range: CurveRange) -> ControlPoint {
    ControlPoint {
        x: clamp(js_round(point.x), CURVE_MIN_X, CURVE_MAX_X),
        y: clamp(point.y, 0.0, range.max_y()),
    }
}

pub fn normalize_interior_point(point: ControlPoint, range: CurveRange) -> ControlPoint {
    ControlPoint {
        x: clamp(js_round(point.x), CURVE_MIN_X + 1.0, CURVE_MAX_X - 1.0),
        y: clamp(point.y, 0.0, range.max_y()),
    }
}

/// Normalize, sort by x, keep the first point per x and add missing endpoints
/// (left at `range.left_default_y()`, right at y = 1).
pub fn normalize_points(points: &[ControlPoint], range: CurveRange) -> Vec<ControlPoint> {
    let mut normalized: Vec<_> =
        points.iter().map(|p| normalize_point(*p, range)).collect();
    normalized.sort_by(|a, b| a.x.total_cmp(&b.x));
    normalized.dedup_by(|later, earlier| later.x == earlier.x);
    if normalized.first().map(|p| p.x) != Some(CURVE_MIN_X) {
        normalized.insert(
            0,
            ControlPoint {
                x: CURVE_MIN_X,
                y: range.left_default_y(),
            },
        );
    }
    if normalized.last().map(|p| p.x) != Some(CURVE_MAX_X) {
        normalized.push(ControlPoint {
            x: CURVE_MAX_X,
            y: 1.0,
        });
    }
    normalized
}

pub fn is_endpoint_point(point: ControlPoint) -> bool {
    point.x == CURVE_MIN_X || point.x == CURVE_MAX_X
}

/// Monotone (Fritsch-Carlson) cubic Hermite LUT through the normalized points.
pub fn build_lut(points: &[ControlPoint], range: CurveRange) -> [f64; 256] {
    let anchors = normalize_points(points, range);
    let n = anchors.len();
    assert!(
        n >= 2,
        "curve requires explicit left and right endpoint clamps"
    );
    assert!(
        anchors[0].x == CURVE_MIN_X,
        "curve must include a left endpoint clamp at x=0"
    );
    assert!(
        anchors[n - 1].x == CURVE_MAX_X,
        "curve must include a right endpoint clamp at x=255"
    );

    let delta: Vec<f64> = anchors
        .windows(2)
        .map(|w| {
            let span = w[1].x - w[0].x;
            assert!(span > 0.0, "curve anchors must be strictly increasing");
            (w[1].y - w[0].y) / span
        })
        .collect();
    let mut tangent = vec![0.0; n];
    tangent[0] = delta[0];
    tangent[n - 1] = delta[delta.len() - 1];
    for i in 1..n - 1 {
        tangent[i] = if delta[i - 1] * delta[i] <= 0.0 {
            0.0
        } else {
            (delta[i - 1] + delta[i]) / 2.0
        };
    }
    for i in 0..delta.len() {
        if delta[i] == 0.0 {
            tangent[i] = 0.0;
            tangent[i + 1] = 0.0;
            continue;
        }
        let a = tangent[i] / delta[i];
        let b = tangent[i + 1] / delta[i];
        let norm = a.hypot(b);
        if norm > 3.0 {
            let scale = 3.0 / norm;
            tangent[i] = scale * a * delta[i];
            tangent[i + 1] = scale * b * delta[i];
        }
    }

    let mut lut = [0.0; 256];
    #[allow(clippy::needless_range_loop)]
    for seg in 0..n - 1 {
        let (start, end) = (anchors[seg], anchors[seg + 1]);
        let span = end.x - start.x;
        for x in start.x as usize..=end.x as usize {
            let t = (x as f64 - start.x) / span;
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            lut[x] = clamp(
                h00 * start.y
                    + h10 * span * tangent[seg]
                    + h01 * end.y
                    + h11 * span * tangent[seg + 1],
                0.0,
                range.max_y(),
            );
        }
    }
    lut
}

/// Linear interpolation of a LUT at fractional `x` in [0, 255]; output clamped to [0, 1].
pub fn sample_curve_value(lut: &[f64; 256], x: f64) -> f64 {
    let x = clamp(x, 0.0, 255.0);
    let lower = x.floor();
    let start = clamp(lut[lower as usize], 0.0, 1.0);
    let end = clamp(lut[x.ceil() as usize], 0.0, 1.0);
    start + (end - start) * (x - lower)
}

/// Integer display label (`Math.round(value * scale)`), "0" for non-finite input.
pub fn value_label(value: f64, scale: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    format!("{}", js_round(value * scale) as i64)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LuminanceHistogram {
    /// Bin heights normalized to the 95th-percentile non-empty bin, capped at 1.
    pub bins: Vec<f64>,
    pub shadows_clipping: bool,
    pub highlights_clipping: bool,
}

/// Rec.709 luminance histogram of strided RGBA samples. `channel_scale` is the
/// channel value representing 1.0 (255 for `u8` data, 1 for float data).
pub fn build_luminance_histogram<T: Copy + Into<f64>>(
    width: usize,
    height: usize,
    rgba: &[T],
    channel_scale: f64,
    bin_count: usize,
    sample_budget: usize,
) -> LuminanceHistogram {
    assert!(
        bin_count > 0,
        "histogram bin count must be greater than zero"
    );
    assert!(
        sample_budget > 0,
        "histogram sample budget must be greater than zero"
    );
    assert!(
        rgba.len() >= width * height * 4,
        "histogram pixel data is too short"
    );
    let mut bins = vec![0.0; bin_count];
    let step = (((width * height) as f64 / sample_budget as f64)
        .sqrt()
        .ceil() as usize)
        .max(1);
    let mut shadows_clipping = false;
    let mut highlights_clipping = false;
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let idx = (y * width + x) * 4;
            let channel = |c: usize| rgba[idx + c].into();
            if channel(3) / channel_scale <= 0.0 {
                continue;
            }
            let lum = clamp(
                (channel(0) * 0.2126 + channel(1) * 0.7152 + channel(2) * 0.0722)
                    / channel_scale,
                0.0,
                1.0,
            );
            let bin = clamp(
                (lum * (bin_count - 1) as f64).floor(),
                0.0,
                (bin_count - 1) as f64,
            ) as usize;
            bins[bin] += 1.0;
            shadows_clipping |= lum <= HISTOGRAM_CLIPPING_EPSILON;
            highlights_clipping |= lum >= 1.0 - HISTOGRAM_CLIPPING_EPSILON;
        }
    }
    let peak = bins.iter().copied().fold(0.0, f64::max);
    if peak == 0.0 {
        return LuminanceHistogram {
            bins,
            shadows_clipping: false,
            highlights_clipping: false,
        };
    }
    let mut non_zero: Vec<f64> = bins.iter().copied().filter(|v| *v > 0.0).collect();
    non_zero.sort_by(f64::total_cmp);
    let clip_peak = if non_zero.len() < HISTOGRAM_SCALE_CLIP_MIN_BINS {
        peak
    } else {
        non_zero[((non_zero.len() - 1) as f64 * HISTOGRAM_SCALE_CLIP_PERCENTILE).floor()
            as usize]
    };
    LuminanceHistogram {
        bins: bins.iter().map(|v| (v / clip_peak).min(1.0)).collect(),
        shadows_clipping,
        highlights_clipping,
    }
}
