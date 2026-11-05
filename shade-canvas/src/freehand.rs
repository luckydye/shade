//! Freehand strokes from `freehand.ts`: sample filtering, RDP simplification,
//! velocity-driven widths, Catmull-Rom -> cubic bezier fitting, and the
//! screen-space variable-width outline (as data; painting is up to the caller).

use crate::types::{Color, Point, WorldTransform};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FreehandPoint {
    pub x: f64,
    pub y: f64,
    pub pressure: Option<f64>,
    pub time: Option<f64>,
    pub velocity: Option<f64>,
    pub width: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FreehandBezierSegment {
    pub cp1x: f64,
    pub cp1y: f64,
    pub cp2x: f64,
    pub cp2y: f64,
    pub x: f64,
    pub y: f64,
    pub width: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FreehandPath {
    pub start: Option<FreehandPoint>,
    pub segments: Vec<FreehandBezierSegment>,
}

/// Outline is always filled with round caps, so TS `lineCap`/`lineJoin` are dropped.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FreehandStrokeStyle {
    pub color: Color,
    pub width: f64,
    pub opacity: f64,
}

impl Default for FreehandStrokeStyle {
    fn default() -> Self {
        Self {
            color: [1.0, 1.0, 1.0, 1.0],
            width: 8.0,
            opacity: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FreehandStroke {
    pub points: Vec<FreehandPoint>,
    pub path: FreehandPath,
    pub style: FreehandStrokeStyle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreehandVelocityWidthOptions {
    /// Defaults to 50% of style width.
    pub min_width: Option<f64>,
    /// Defaults to 180% of style width.
    pub max_width: Option<f64>,
    pub scale: f64,
    /// Blend factor for consecutive widths, clamped to [0, 1].
    pub smoothing: f64,
    /// By default faster strokes get thinner.
    pub invert: bool,
}

impl Default for FreehandVelocityWidthOptions {
    fn default() -> Self {
        Self {
            min_width: None,
            max_width: None,
            scale: 10.0,
            smoothing: 0.65,
            invert: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreehandStrokeOptions {
    /// Minimum world distance between retained samples.
    pub min_distance: f64,
    /// RDP tolerance in world units; 0 keeps all samples.
    pub simplify_tolerance: f64,
    /// Max width error simplification may introduce. Defaults to 15% of style width.
    pub simplify_width_tolerance: Option<f64>,
    /// Catmull-Rom strength in [0, 1]; 0 gives straight segments.
    pub smoothing: f64,
    pub velocity_width: Option<FreehandVelocityWidthOptions>,
    pub style: FreehandStrokeStyle,
}

impl Default for FreehandStrokeOptions {
    fn default() -> Self {
        Self {
            min_distance: 0.0,
            simplify_tolerance: 0.0,
            simplify_width_tolerance: None,
            smoothing: 1.0,
            velocity_width: None,
            style: FreehandStrokeStyle::default(),
        }
    }
}

pub fn distance_sq(a: &FreehandPoint, b: &FreehandPoint) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

pub fn corner_damping(
    previous: &FreehandPoint,
    current: &FreehandPoint,
    next: &FreehandPoint,
) -> f64 {
    let (in_x, in_y) = (current.x - previous.x, current.y - previous.y);
    let (out_x, out_y) = (next.x - current.x, next.y - current.y);
    let in_len = in_x.hypot(in_y);
    let out_len = out_x.hypot(out_y);
    if in_len == 0.0 || out_len == 0.0 {
        return 0.0;
    }
    // Right angles and tighter turns become corners so handles cannot loop.
    ((in_x * out_x + in_y * out_y) / (in_len * out_len)).clamp(0.0, 1.0)
}

pub fn clamped_handle(
    current: &FreehandPoint,
    tangent_previous: &FreehandPoint,
    tangent_next: &FreehandPoint,
    segment_length: f64,
    smoothing: f64,
    damping: f64,
) -> Point {
    let raw_x = ((tangent_next.x - tangent_previous.x) * smoothing * damping) / 6.0;
    let raw_y = ((tangent_next.y - tangent_previous.y) * smoothing * damping) / 6.0;
    let raw_length = raw_x.hypot(raw_y);
    let max_length = segment_length * 0.4 * damping;
    if raw_length == 0.0 || max_length == 0.0 {
        return Point {
            x: current.x,
            y: current.y,
        };
    }
    let scale = (max_length / raw_length).min(1.0);
    Point {
        x: current.x + raw_x * scale,
        y: current.y + raw_y * scale,
    }
}

pub fn point_segment_t(
    point: &FreehandPoint,
    start: &FreehandPoint,
    end: &FreehandPoint,
) -> f64 {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq == 0.0 {
        return 0.0;
    }
    (((point.x - start.x) * dx + (point.y - start.y) * dy) / len_sq).clamp(0.0, 1.0)
}

pub fn point_segment_distance_sq(
    point: &FreehandPoint,
    start: &FreehandPoint,
    end: &FreehandPoint,
) -> f64 {
    let t = point_segment_t(point, start, end);
    let ox = point.x - (start.x + t * (end.x - start.x));
    let oy = point.y - (start.y + t * (end.y - start.y));
    ox * ox + oy * oy
}

pub fn width_interpolation_error(
    point: &FreehandPoint,
    start: &FreehandPoint,
    end: &FreehandPoint,
) -> f64 {
    let (Some(width), Some(start_width), Some(end_width)) =
        (point.width, start.width, end.width)
    else {
        return 0.0;
    };
    let t = point_segment_t(point, start, end);
    (width - (start_width + (end_width - start_width) * t)).abs()
}

/// Drop samples closer than `min_distance` to the last kept one; the final
/// sample is always retained.
pub fn filter_freehand_points(
    points: &[FreehandPoint],
    min_distance: f64,
) -> Vec<FreehandPoint> {
    let Some(first) = points.first() else {
        return Vec::new();
    };
    if min_distance <= 0.0 {
        return points.to_vec();
    }
    let min_distance_sq = min_distance * min_distance;
    let mut filtered = vec![*first];
    for point in &points[1..] {
        if distance_sq(point, filtered.last().unwrap()) >= min_distance_sq {
            filtered.push(*point);
        }
    }
    let last = points[points.len() - 1];
    if distance_sq(&last, filtered.last().unwrap()) > 0.0 {
        filtered.push(last);
    }
    filtered
}

/// Ramer-Douglas-Peucker on position and (optionally) width. Pass
/// `f64::INFINITY` as `width_tolerance` to ignore widths.
pub fn simplify_freehand_points(
    points: &[FreehandPoint],
    tolerance: f64,
    width_tolerance: f64,
) -> Vec<FreehandPoint> {
    if points.len() <= 2 || (tolerance <= 0.0 && !width_tolerance.is_finite()) {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0, points.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        let mut max_score = 0.0;
        let mut max_index = None;
        for i in start + 1..end {
            let dist_sq =
                point_segment_distance_sq(&points[i], &points[start], &points[end]);
            let distance_score = if tolerance > 0.0 {
                dist_sq.sqrt() / tolerance
            } else if dist_sq > 0.0 {
                f64::INFINITY
            } else {
                0.0
            };
            let width_score = if width_tolerance.is_finite() && width_tolerance > 0.0 {
                width_interpolation_error(&points[i], &points[start], &points[end])
                    / width_tolerance
            } else {
                0.0
            };
            let score = distance_score.max(width_score);
            if score > max_score {
                max_score = score;
                max_index = Some(i);
            }
        }
        if let Some(index) = max_index.filter(|_| max_score > 1.0) {
            keep[index] = true;
            stack.push((start, index));
            stack.push((index, end));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter(|(_, keep)| *keep)
        .map(|(p, _)| *p)
        .collect()
}

/// Assign per-point widths: style width when `options` is `None`, otherwise
/// velocity-mapped widths smoothed forwards then backwards.
pub fn add_velocity_widths(
    points: &[FreehandPoint],
    style: &FreehandStrokeStyle,
    options: Option<&FreehandVelocityWidthOptions>,
) -> Vec<FreehandPoint> {
    let mut scaled = points.to_vec();
    if scaled.is_empty() {
        return scaled;
    }
    let Some(options) = options else {
        for point in &mut scaled {
            point.width = Some(point.width.unwrap_or(style.width));
        }
        return scaled;
    };

    let min_width = options.min_width.unwrap_or(style.width * 0.5);
    let max_width = options.max_width.unwrap_or(style.width * 1.8);
    // min_width may exceed max_width, so not `f64::clamp` (which panics); TS order: max(min, min(max, w)).
    #[allow(clippy::manual_clamp)]
    let clamp_width = |w: f64| w.min(max_width).max(min_width);
    let smoothing = options.smoothing.clamp(0.0, 1.0);
    let range = (max_width - min_width).max(0.0);
    let target_width = |velocity: f64| {
        let normalized = (velocity * options.scale).clamp(0.0, 1.0);
        min_width
            + range
                * if options.invert {
                    normalized
                } else {
                    1.0 - normalized
                }
    };
    let mut previous_width = style.width;

    scaled[0].velocity = Some(scaled[0].velocity.unwrap_or(0.0));
    match (scaled.get(1).and_then(|p| p.time), scaled[0].time) {
        (Some(t1), Some(t0)) => {
            let velocity =
                distance_sq(&scaled[1], &scaled[0]).sqrt() / (t1 - t0).max(1.0);
            scaled[0].velocity = Some(velocity);
            scaled[0].width = Some(clamp_width(target_width(velocity)));
            previous_width = scaled[0].width.unwrap();
        }
        _ => scaled[0].width = Some(clamp_width(scaled[0].width.unwrap_or(style.width))),
    }

    for i in 1..scaled.len() {
        let previous = scaled[i - 1];
        let point = &mut scaled[i];
        let dt = (point.time.unwrap_or(i as f64)
            - previous.time.unwrap_or((i - 1) as f64))
        .max(1.0);
        let velocity = distance_sq(point, &previous).sqrt() / dt;
        let width =
            previous_width * smoothing + target_width(velocity) * (1.0 - smoothing);
        point.velocity = Some(velocity);
        point.width = Some(clamp_width(width));
        previous_width = point.width.unwrap();
    }

    let mut next_width = scaled[scaled.len() - 1].width.unwrap_or(style.width);
    for point in scaled.iter_mut().rev().skip(1) {
        let width = point.width.unwrap_or(style.width);
        point.width = Some(clamp_width(
            next_width * smoothing + width * (1.0 - smoothing),
        ));
        next_width = point.width.unwrap();
    }
    scaled
}

pub fn build_freehand_path(
    points: &[FreehandPoint],
    options: &FreehandStrokeOptions,
) -> FreehandPath {
    let style = &options.style;
    let filtered = filter_freehand_points(points, options.min_distance);
    let sized = add_velocity_widths(&filtered, style, options.velocity_width.as_ref());
    let width_tolerance = options
        .simplify_width_tolerance
        .unwrap_or(style.width * 0.15);
    let simplified =
        simplify_freehand_points(&sized, options.simplify_tolerance, width_tolerance);
    let Some(start) = simplified.first() else {
        return FreehandPath::default();
    };

    let smoothing = options.smoothing.clamp(0.0, 1.0);
    let last = simplified.len() - 1;
    let segments = (0..last)
        .map(|i| {
            let p0 = &simplified[i.saturating_sub(1)];
            let p1 = &simplified[i];
            let p2 = &simplified[i + 1];
            let p3 = &simplified[(i + 2).min(last)];
            let segment_length = distance_sq(p1, p2).sqrt();
            let p1_damping = if i == 0 {
                1.0
            } else {
                corner_damping(p0, p1, p2)
            };
            let p2_damping = if i + 2 >= simplified.len() {
                1.0
            } else {
                corner_damping(p1, p2, p3)
            };
            let cp1 = clamped_handle(p1, p0, p2, segment_length, smoothing, p1_damping);
            let cp2_forward =
                clamped_handle(p2, p1, p3, segment_length, smoothing, p2_damping);
            FreehandBezierSegment {
                cp1x: cp1.x,
                cp1y: cp1.y,
                cp2x: p2.x - (cp2_forward.x - p2.x),
                cp2y: p2.y - (cp2_forward.y - p2.y),
                x: p2.x,
                y: p2.y,
                width: p2.width,
            }
        })
        .collect();
    FreehandPath {
        start: Some(*start),
        segments,
    }
}

/// Note (TS parity): the retained points are filtered and sized once here and
/// then filtered/sized again inside `build_freehand_path`.
pub fn build_freehand_stroke(
    points: &[FreehandPoint],
    options: &FreehandStrokeOptions,
) -> FreehandStroke {
    let retained = add_velocity_widths(
        &filter_freehand_points(points, options.min_distance),
        &options.style,
        options.velocity_width.as_ref(),
    );
    FreehandStroke {
        path: build_freehand_path(&retained, options),
        points: retained,
        style: options.style,
    }
}

/// Incremental stroke builder. `start_at` defers the first sample until the
/// pointer has moved at least `min_distance`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FreehandStrokeBuilder {
    pub options: FreehandStrokeOptions,
    pub points: Vec<FreehandPoint>,
    pub pending_start: Option<FreehandPoint>,
}

impl FreehandStrokeBuilder {
    pub fn new(options: FreehandStrokeOptions) -> Self {
        Self {
            options,
            points: Vec::new(),
            pending_start: None,
        }
    }

    pub fn stroke(&self) -> FreehandStroke {
        build_freehand_stroke(&self.points, &self.options)
    }

    pub fn start_at(&mut self, point: FreehandPoint) -> FreehandStroke {
        self.points.clear();
        self.pending_start = Some(point);
        self.stroke()
    }

    pub fn add_point(&mut self, point: FreehandPoint) -> FreehandStroke {
        let min_distance = self.options.min_distance;
        let far_from = |other: &FreehandPoint| {
            min_distance <= 0.0
                || distance_sq(&point, other) >= min_distance * min_distance
        };
        if let Some(pending) = self.pending_start {
            if far_from(&pending) {
                self.points.extend([pending, point]);
                self.pending_start = None;
            }
        } else if self.points.last().is_none_or(far_from) {
            self.points.push(point);
        }
        self.stroke()
    }

    pub fn finish(&mut self) -> FreehandStroke {
        self.pending_start = None;
        self.stroke()
    }

    pub fn reset(&mut self, first_point: Option<FreehandPoint>) {
        self.points = first_point.into_iter().collect();
        self.pending_start = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenStrokeSample {
    pub x: f64,
    pub y: f64,
    pub width: f64,
}

/// Variable-width outline in screen space. Paint as: `left` edge (quadratic
/// midpoint smoothing), round cap at `end`, reversed `right` edge, round cap
/// at `start`, close and fill.
#[derive(Debug, Clone, PartialEq)]
pub enum FreehandOutline {
    Dot(ScreenStrokeSample),
    Ribbon {
        left: Vec<Point>,
        right: Vec<Point>,
        start: ScreenStrokeSample,
        end: ScreenStrokeSample,
    },
}

pub fn cubic(a: f64, b: f64, c: f64, d: f64, t: f64) -> f64 {
    let mt = 1.0 - t;
    mt * mt * mt * a + 3.0 * mt * mt * t * b + 3.0 * mt * t * t * c + t * t * t * d
}

pub fn smoothstep(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

pub fn sample_freehand_path(
    path: &FreehandPath,
    t: WorldTransform,
    style: &FreehandStrokeStyle,
) -> Vec<ScreenStrokeSample> {
    let Some(start) = path.start else {
        return Vec::new();
    };
    let mut samples = vec![ScreenStrokeSample {
        x: start.x * t.scale + t.dx,
        y: start.y * t.scale + t.dy,
        width: (start.width.unwrap_or(style.width) * t.scale).max(0.5),
    }];
    let (mut from_x, mut from_y) = (start.x, start.y);
    let mut from_width = start.width.unwrap_or(style.width);

    for s in &path.segments {
        let control_length = (s.cp1x - from_x).hypot(s.cp1y - from_y)
            + (s.cp2x - s.cp1x).hypot(s.cp2y - s.cp1y)
            + (s.x - s.cp2x).hypot(s.y - s.cp2y);
        let sample_count =
            ((control_length * t.scale) / 8.0).ceil().clamp(3.0, 32.0) as usize;
        let to_width = s.width.unwrap_or(style.width);
        for i in 1..=sample_count {
            let k = i as f64 / sample_count as f64;
            let width = from_width + (to_width - from_width) * smoothstep(k);
            samples.push(ScreenStrokeSample {
                x: cubic(from_x, s.cp1x, s.cp2x, s.x, k) * t.scale + t.dx,
                y: cubic(from_y, s.cp1y, s.cp2y, s.y, k) * t.scale + t.dy,
                width: (width * t.scale).max(0.5),
            });
        }
        (from_x, from_y, from_width) = (s.x, s.y, to_width);
    }
    samples
}

pub fn filter_screen_samples(samples: &[ScreenStrokeSample]) -> Vec<ScreenStrokeSample> {
    if samples.len() <= 2 {
        return samples.to_vec();
    }
    let mut filtered = vec![samples[0]];
    for sample in &samples[1..samples.len() - 1] {
        let previous = filtered.last().unwrap();
        let dist = (sample.x - previous.x).hypot(sample.y - previous.y);
        if dist >= 0.75 || (sample.width - previous.width).abs() >= 0.25 {
            filtered.push(*sample);
        }
    }
    let last = samples[samples.len() - 1];
    let previous = filtered.last().unwrap();
    if (last.x - previous.x).hypot(last.y - previous.y) > 0.0 {
        filtered.push(last);
    }
    filtered
}

pub fn tangent_for_sample(samples: &[ScreenStrokeSample], index: usize) -> Option<Point> {
    let sample = samples[index];
    let gap =
        |a: &ScreenStrokeSample, b: &ScreenStrokeSample| (a.x - b.x).hypot(a.y - b.y);
    let mut previous = samples[index.saturating_sub(1)];
    let mut next = samples[(index + 1).min(samples.len() - 1)];
    let mut i = index as isize - 2;
    while i >= 0 && gap(&sample, &previous) < 1.0 {
        previous = samples[i as usize];
        i -= 1;
    }
    let mut i = index + 2;
    while i < samples.len() && gap(&next, &sample) < 1.0 {
        next = samples[i];
        i += 1;
    }
    let (dx, dy) = (next.x - previous.x, next.y - previous.y);
    let len = dx.hypot(dy);
    (len != 0.0).then(|| Point {
        x: dx / len,
        y: dy / len,
    })
}

pub fn freehand_outline(
    path: &FreehandPath,
    transform: WorldTransform,
    style: &FreehandStrokeStyle,
) -> Option<FreehandOutline> {
    let filtered = filter_screen_samples(&sample_freehand_path(path, transform, style));
    match filtered.as_slice() {
        [] => return None,
        [dot] => return Some(FreehandOutline::Dot(*dot)),
        _ => {}
    }
    let mut left = Vec::new();
    let mut right = Vec::new();
    for (i, sample) in filtered.iter().enumerate() {
        let Some(tangent) = tangent_for_sample(&filtered, i) else {
            continue;
        };
        let (nx, ny) = (-tangent.y, tangent.x);
        let half = sample.width / 2.0;
        left.push(Point {
            x: sample.x + nx * half,
            y: sample.y + ny * half,
        });
        right.push(Point {
            x: sample.x - nx * half,
            y: sample.y - ny * half,
        });
    }
    if left.is_empty() {
        return None;
    }
    Some(FreehandOutline::Ribbon {
        left,
        right,
        start: filtered[0],
        end: filtered[filtered.len() - 1],
    })
}
