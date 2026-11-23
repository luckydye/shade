//! Controls shared by the apps: the bar slider's look, the color balance
//! wheel, the curve chart and the drawing helpers they use. Each app sizes them and drives
//! them with its own input (mouse on desktop, touch on mobile).

use std::sync::Arc;

use gpui::{
    div, point, prelude::*, px, quad, relative, size, AnyElement, BorderStyle, Bounds,
    Div, Hsla, PathBuilder, Pixels, RenderImage, SharedString, Stateful, Window,
};
use gpui_component::h_flex;
use shade_lib::curve::{
    build_lut, is_endpoint_point, normalize_interior_point, sample_curve_value,
    ControlPoint, LuminanceHistogram,
};
use crate::canvas_math::scope::WheelGeometry;

use crate::adjustments::CurveKind;
use crate::theme::Style;

pub fn circle(
    window: &mut Window,
    center: gpui::Point<Pixels>,
    radius: f32,
    fill: Hsla,
    border: f32,
    border_color: Hsla,
) {
    let r = px(radius);
    window.paint_quad(quad(
        Bounds::new(point(center.x - r, center.y - r), size(r * 2., r * 2.)),
        r,
        fill,
        px(border),
        border_color,
        BorderStyle::Solid,
    ));
}

pub fn stroke(
    window: &mut Window,
    points: &[gpui::Point<Pixels>],
    width: f32,
    color: Hsla,
    dash: Option<&[Pixels]>,
) {
    let mut builder = PathBuilder::stroke(px(width));
    if let Some(dash) = dash {
        builder = builder.dash_array(dash);
    }
    for (index, p) in points.iter().enumerate() {
        if index == 0 {
            builder.move_to(*p);
        } else {
            builder.line_to(*p);
        }
    }
    window.paint_path(builder.build().expect("valid stroke path"), color);
}

/// Where the color wheel disk sits inside the widget bounds.
#[derive(Clone, Copy)]
pub struct ColorWheelGeometry {
    pub center: gpui::Point<Pixels>,
    /// Wheel geometry of the disk, local to its square.
    pub disk: WheelGeometry,
    pub disk_bounds: Bounds<Pixels>,
}

impl ColorWheelGeometry {
    pub fn new(bounds: Bounds<Pixels>, disk_size: f64) -> Self {
        let center = bounds.center();
        let half = px(disk_size as f32 / 2.);
        Self {
            center,
            disk: WheelGeometry::new(disk_size),
            disk_bounds: Bounds::new(
                point(center.x - half, center.y - half),
                size(half * 2., half * 2.),
            ),
        }
    }

    /// Pixels per unit of puck travel.
    pub fn puck_scale(&self) -> f32 {
        self.disk.scope_radius as f32
    }

    pub fn puck_position(&self, x: f32, y: f32) -> gpui::Point<Pixels> {
        let s = self.puck_scale();
        point(self.center.x + px(x * s), self.center.y + px(y * s))
    }
}

pub struct ColorWheelView {
    pub image: Arc<RenderImage>,
    pub disk_size: f64,
    pub puck: (f32, f32),
}

/// Paint a color balance wheel into `bounds`: the disk, its axes and the
/// puck.
pub fn paint_color_wheel(
    bounds: Bounds<Pixels>,
    view: &ColorWheelView,
    style: Style,
    window: &mut Window,
) {
    let g = ColorWheelGeometry::new(bounds, view.disk_size);
    window
        .paint_image(
            g.disk_bounds,
            g.disk_bounds,
            (g.disk_bounds.size.width / 2.).into(),
            view.image.clone(),
            0,
            false,
        )
        .expect("failed to paint the color wheel");
    let r = px(g.puck_scale());
    let center = g.center;
    let guide = style.vectorscope_guide_soft;
    stroke(
        window,
        &[point(center.x - r, center.y), point(center.x + r, center.y)],
        1.,
        guide,
        None,
    );
    stroke(
        window,
        &[point(center.x, center.y - r), point(center.x, center.y + r)],
        1.,
        guide,
        None,
    );
    let puck = g.puck_position(view.puck.0, view.puck.1);
    circle(
        window,
        puck,
        5.,
        style.text_strong,
        1.5,
        style.vectorscope_point_stroke,
    );
}

pub struct SliderBar {
    pub fraction: f32,
    /// Fill color; neutral when `None`.
    pub accent: Option<Hsla>,
    pub dragging: bool,
}

/// Blender-style bar slider, without size or input: a rounded track filled
/// from the left up to `fraction`, `label` inside on the left and `value` on
/// the right in `text_size`. Track and fill light up on hover and while
/// dragging. Each app sets its height and handles input.
pub fn slider_track(
    id: impl Into<SharedString>,
    bar: SliderBar,
    label: AnyElement,
    value: AnyElement,
    text_size: Pixels,
    style: Style,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let fill = |alpha: f32| match bar.accent {
        Some(accent) => accent.opacity(alpha * 2.),
        None => style.slider_fill.opacity(alpha / 0.2),
    };
    let (track, track_hover, fill_idle, fill_hover) = match bar.dragging {
        true => (
            style.slider_track_hover,
            style.slider_track_hover,
            fill(0.34),
            fill(0.34),
        ),
        false => (
            style.slider_track,
            style.slider_track_hover,
            fill(0.2),
            fill(0.27),
        ),
    };
    div()
        .id(id.clone())
        .group(id.clone())
        .relative()
        .w_full()
        .rounded(px(6.))
        .bg(track)
        .hover(|s| s.bg(track_hover))
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(relative(bar.fraction))
                // Clipping by the track is rectangular, so the fill rounds itself.
                .rounded(px(6.))
                .bg(fill_idle)
                .group_hover(id.clone(), |s| s.bg(fill_hover)),
        )
        .child(
            h_flex()
                .absolute()
                .size_full()
                .px(px(10.))
                .justify_between()
                .text_size(text_size)
                .text_color(if bar.dragging {
                    style.text
                } else {
                    style.text_strong
                })
                .group_hover(id, |s| s.text_color(style.text))
                .child(label)
                .child(value),
        )
}

/// Fraction of the chart height the tallest histogram bin reaches.
pub const HISTOGRAM_HEIGHT: f32 = 0.85;
/// The clipping arrow at the top edge of a curve chart.
pub const CLIP_ARROW_HALF_WIDTH: Pixels = px(4.5);
pub const CLIP_ARROW_HEIGHT: Pixels = px(6.);

pub struct CurveView {
    pub kind: CurveKind,
    pub points: Vec<ControlPoint>,
    pub histogram: Option<LuminanceHistogram>,
    /// Viewport tone sample (tone curve only), 0..=1.
    pub tone_sample: Option<f64>,
    pub dragging: Option<ControlPoint>,
}

/// Local chart position of a curve point.
pub fn curve_position(
    kind: CurveKind,
    point_: ControlPoint,
    bounds: Bounds<Pixels>,
) -> gpui::Point<Pixels> {
    let max_y = kind.range().max_y();
    point(
        bounds.left() + bounds.size.width * (point_.x / 255.) as f32,
        bounds.top() + bounds.size.height * ((max_y - point_.y) / max_y) as f32,
    )
}

/// Paint a curve chart into `bounds`: guides, the histogram, the identity
/// line, the curve and its points.
pub fn paint_curve(
    bounds: Bounds<Pixels>,
    view: &CurveView,
    style: Style,
    window: &mut Window,
) {
    let (w, h) = (bounds.size.width, bounds.size.height);
    let (left, top) = (bounds.left(), bounds.top());
    window.paint_quad(gpui::fill(bounds, style.curve_bg));
    for (_, _, value) in shade_lib::curve::TONE_THRESHOLD_BOUNDARIES {
        let x = left + w * value as f32;
        stroke(
            window,
            &[point(x, top), point(x, top + h)],
            1.,
            style.curve_guide,
            None,
        );
        if view.kind == CurveKind::Tone {
            let y = top + h * (1. - value as f32);
            stroke(
                window,
                &[point(left, y), point(left + w, y)],
                1.,
                style.curve_guide,
                None,
            );
        }
    }
    if let Some(histogram) = &view.histogram {
        let last = (histogram.bins.len().max(2) - 1) as f32;
        let outline: Vec<_> = histogram
            .bins
            .iter()
            .enumerate()
            .map(|(i, v)| {
                point(
                    left + w * (i as f32 / last),
                    top + h * (1. - *v as f32 * HISTOGRAM_HEIGHT),
                )
            })
            .collect();
        let mut polygon = vec![point(left, top + h)];
        polygon.extend(outline.iter().copied());
        polygon.push(point(left + w, top + h));
        fill_polygon(window, &polygon, style.curve_stroke.opacity(0.07));
        stroke(window, &outline, 1., style.curve_stroke.opacity(0.18), None);
        // Clipping: a small arrow hanging from the top edge over the clipped end.
        let arrow = |tip_x: Pixels| {
            [
                point(tip_x - CLIP_ARROW_HALF_WIDTH, top),
                point(tip_x + CLIP_ARROW_HALF_WIDTH, top),
                point(tip_x, top + CLIP_ARROW_HEIGHT),
            ]
        };
        let color = style.curve_stroke.opacity(0.85);
        if histogram.shadows_clipping {
            fill_polygon(window, &arrow(left + CLIP_ARROW_HALF_WIDTH), color);
        }
        if histogram.highlights_clipping {
            fill_polygon(window, &arrow(left + w - CLIP_ARROW_HALF_WIDTH), color);
        }
    }
    let mid_line = match view.kind {
        CurveKind::Tone => [point(left, top + h), point(left + w, top)],
        CurveKind::Ls => [point(left, top + h * 0.5), point(left + w, top + h * 0.5)],
    };
    stroke(window, &mid_line, 1., style.curve_mid_line, None);
    let lut = build_lut(&view.points, view.kind.range());
    let path: Vec<_> = lut
        .iter()
        .enumerate()
        .map(|(x, y)| {
            curve_position(view.kind, ControlPoint { x: x as f64, y: *y }, bounds)
        })
        .collect();
    if let (CurveKind::Tone, Some(sample)) = (view.kind, view.tone_sample) {
        let x = sample * 255.;
        let guide = curve_position(
            view.kind,
            ControlPoint {
                x,
                y: sample_curve_value(&lut, x),
            },
            bounds,
        );
        circle(
            window,
            guide,
            4.,
            style.curve_guide_mid.opacity(0.6),
            0.,
            style.curve_guide_mid,
        );
    }
    stroke(window, &path, 1.5, style.curve_stroke, None);
    for p in &view.points {
        let center = curve_position(view.kind, *p, bounds);
        let fill = if view.dragging == Some(*p) {
            style.curve_stroke
        } else {
            style.curve_bg
        };
        circle(window, center, 4.5, fill, 1.5, style.curve_stroke);
    }
}

pub fn fill_polygon(window: &mut Window, points: &[gpui::Point<Pixels>], color: Hsla) {
    let mut builder = PathBuilder::fill();
    for (index, p) in points.iter().enumerate() {
        if index == 0 {
            builder.move_to(*p);
        } else {
            builder.line_to(*p);
        }
    }
    builder.close();
    window.paint_path(builder.build().expect("valid fill path"), color);
}

/// Index of the curve point within `radius` of `position` in a chart at
/// `bounds`.
pub fn curve_point_at(
    kind: CurveKind,
    points: &[ControlPoint],
    position: gpui::Point<Pixels>,
    bounds: Bounds<Pixels>,
    radius: f32,
) -> Option<usize> {
    points.iter().position(|p| {
        let d = curve_position(kind, *p, bounds) - position;
        f32::from(d.x).hypot(f32::from(d.y)) <= radius
    })
}

/// A new interior curve point at `position` in a chart at `bounds`.
pub fn new_curve_point(
    kind: CurveKind,
    position: gpui::Point<Pixels>,
    bounds: Bounds<Pixels>,
) -> ControlPoint {
    let local = position - bounds.origin;
    normalize_interior_point(
        ControlPoint {
            x: f64::from(local.x / bounds.size.width) * 255.,
            y: kind.range().max_y() * (1. - f64::from(local.y / bounds.size.height)),
        },
        kind.range(),
    )
}

/// `start` dragged by `travel` in a chart of `size`; endpoints only move
/// vertically.
pub fn dragged_curve_point(
    kind: CurveKind,
    start: ControlPoint,
    travel: gpui::Point<Pixels>,
    size: gpui::Size<Pixels>,
) -> ControlPoint {
    let max_y = kind.range().max_y();
    let moved = ControlPoint {
        x: start.x + f64::from(travel.x / size.width) * 255.,
        y: start.y - f64::from(travel.y / size.height) * max_y,
    };
    match is_endpoint_point(start) {
        true => ControlPoint {
            x: start.x,
            y: moved.y.clamp(0., max_y),
        },
        false => normalize_interior_point(moved, kind.range()),
    }
}
