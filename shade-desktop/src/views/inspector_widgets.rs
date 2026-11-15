//! Painted inspector controls: the slider track (`Slider.tsx`), the curve
//! editor (`CurveEditorBase.tsx`) and the HSL wheel / vectorscope
//! (`ColorWheel.tsx`). Each takes the data to draw plus a mouse-down
//! callback that receives the element bounds; dragging is driven by the
//! owner (`Inspector`).

use std::sync::Arc;

use gpui::{
    canvas, div, point, prelude::*, px, quad, relative, size, AnyElement, App,
    BorderStyle, Bounds, Canvas, CursorStyle, DispatchPhase, Div, Hitbox, HitboxBehavior,
    Hsla, MouseButton, MouseDownEvent, PathBuilder, Pixels, RenderImage, SharedString,
    Stateful, Window,
};
use gpui_component::h_flex;
use shade_canvas::curve::{
    build_lut, sample_curve_value, ControlPoint, LuminanceHistogram,
};
use shade_canvas::scope::{
    build_wheel_lut, hue_to_scope_unit_vector, rgb_to_scope_vector, WheelGeometry,
    WheelPoint, SCOPE_TARGETS, SKIN_TONE_HUE,
};

use shade_gpui::adjustments::CurveKind;
use shade_gpui::theme::{c, Style, FONT_SIZE_SM};

pub type OnDown = Box<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut App)>;

pub const SLIDER_HEIGHT: Pixels = px(24.);
pub const CURVE_HEIGHT: Pixels = px(120.);
/// Fraction of the chart height the tallest histogram bin reaches.
pub const HISTOGRAM_HEIGHT: f32 = 0.85;
/// Tone curve side: square at the inspector's content width, so both axes
/// get the same resolution.
pub const TONE_CURVE_SIZE: Pixels = px(260.);
/// Hit radius of curve points and wheel handles.
pub const CURVE_HIT_RADIUS: f32 = 14.;
pub const WHEEL_HIT_RADIUS: f32 = 12.;

/// A canvas that paints with `paint` and reports left mouse downs inside it.
pub fn interactive_canvas(
    cursor: CursorStyle,
    paint: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    on_down: OnDown,
) -> Canvas<Hitbox> {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox: Hitbox, window, cx| {
            paint(bounds, window, cx);
            window.set_cursor_style(cursor, &hitbox);
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && hitbox.is_hovered(window)
                {
                    on_down(event, bounds, window, cx);
                }
            });
        },
    )
}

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

pub struct SliderBar {
    pub fraction: f32,
    /// Fill color; neutral when `None`.
    pub accent: Option<Hsla>,
    pub dragging: bool,
}

/// Blender-style bar slider: a rounded track filled from the left up to
/// `fraction`, `label` inside on the left and `value` on the right. Track
/// and fill light up on hover and while dragging; presses go to `on_down`.
pub fn slider_bar(
    id: impl Into<SharedString>,
    bar: SliderBar,
    label: AnyElement,
    value: AnyElement,
    style: Style,
    on_down: OnDown,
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
        .h(SLIDER_HEIGHT)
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
            interactive_canvas(CursorStyle::ResizeLeftRight, |_, _, _| {}, on_down)
                .absolute()
                .size_full(),
        )
        .child(
            h_flex()
                .absolute()
                .size_full()
                .px(px(10.))
                .justify_between()
                .text_size(FONT_SIZE_SM)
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

pub fn curve_editor(view: CurveView, style: Style, on_down: OnDown) -> Canvas<Hitbox> {
    interactive_canvas(
        CursorStyle::Crosshair,
        move |bounds, window, _| {
            let (w, h) = (bounds.size.width, bounds.size.height);
            let (left, top) = (bounds.left(), bounds.top());
            window.paint_quad(gpui::fill(bounds, style.curve_bg));
            for (_, _, value) in shade_canvas::curve::TONE_THRESHOLD_BOUNDARIES {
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
                let white = style.curve_stroke.opacity(0.3);
                if histogram.shadows_clipping {
                    stroke(
                        window,
                        &[point(left + px(0.5), top), point(left + px(0.5), top + h)],
                        1.,
                        white,
                        None,
                    );
                }
                if histogram.highlights_clipping {
                    let x = left + w - px(0.5);
                    stroke(window, &[point(x, top), point(x, top + h)], 1., white, None);
                }
            }
            let mid_line = match view.kind {
                CurveKind::Tone => [point(left, top + h), point(left + w, top)],
                CurveKind::Ls => {
                    [point(left, top + h * 0.5), point(left + w, top + h * 0.5)]
                }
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
        },
        on_down,
    )
}

pub struct WheelView {
    pub points: [WheelPoint; 3],
    pub colors: [Hsla; 3],
    pub active: usize,
    pub image: Option<Arc<RenderImage>>,
    /// Shift-constrained drag of this handle: draw its hue axis.
    pub constrained: Option<usize>,
}

/// Window position of a wheel-local position.
pub fn wheel_position(bounds: Bounds<Pixels>, x: f64, y: f64) -> gpui::Point<Pixels> {
    point(bounds.left() + px(x as f32), bounds.top() + px(y as f32))
}

pub fn hsl_wheel(view: WheelView, style: Style, on_down: OnDown) -> Canvas<Hitbox> {
    interactive_canvas(
        CursorStyle::Crosshair,
        move |bounds, window, _| {
            let side = f32::from(bounds.size.width) as f64;
            let g = WheelGeometry::new(side);
            let at = |x: f64, y: f64| wheel_position(bounds, x, y);
            let along = |hue: f64, radius: f64| {
                let unit = hue_to_scope_unit_vector(hue);
                at(g.center + radius * unit.x, g.center + radius * unit.y)
            };
            match &view.image {
                Some(image) => window
                    .paint_image(bounds, bounds, px(0.).into(), image.clone(), 0, false)
                    .expect("failed to paint the vectorscope"),
                None => circle(
                    window,
                    at(g.center, g.center),
                    g.ring_outer as f32,
                    c(0x050505),
                    0.,
                    c(0x050505),
                ),
            }
            let targets: Vec<_> = SCOPE_TARGETS
                .iter()
                .map(|(_, _, rgb)| {
                    let v = rgb_to_scope_vector(rgb[0], rgb[1], rgb[2]);
                    at(
                        g.center + v.x * g.scope_radius,
                        g.center + v.y * g.scope_radius,
                    )
                })
                .collect();
            fill_polygon(window, &targets, style.vectorscope_srgb_fill);
            let mut outline = targets.clone();
            outline.push(targets[0]);
            stroke(window, &outline, 1., style.vectorscope_srgb_stroke, None);
            let center = at(g.center, g.center);
            circle(
                window,
                center,
                g.scope_radius as f32,
                gpui::transparent_black(),
                1.1,
                style.vectorscope_guide_soft,
            );
            let r = g.scope_radius;
            stroke(
                window,
                &[at(g.center - r, g.center), at(g.center + r, g.center)],
                1.,
                style.vectorscope_guide_soft,
                None,
            );
            stroke(
                window,
                &[at(g.center, g.center - r), at(g.center, g.center + r)],
                1.,
                style.vectorscope_guide_soft,
                None,
            );
            stroke(
                window,
                &[center, along(SKIN_TONE_HUE, r)],
                1.25,
                c(0xffffff).opacity(0.82),
                None,
            );
            circle(
                window,
                center,
                g.zero_ring as f32,
                gpui::transparent_black(),
                1.,
                style.vectorscope_guide,
            );
            let lut = build_wheel_lut(&view.points);
            let mut graph: Vec<_> = (0..360)
                .map(|d| along(d as f64, g.radius_to_px(lut[d])))
                .collect();
            graph.push(graph[0]);
            stroke(window, &graph, 1.5, style.vectorscope_graph, None);
            circle(
                window,
                center,
                2.5,
                style.vectorscope_center,
                0.,
                style.vectorscope_center,
            );
            for ((_, color, _), target) in SCOPE_TARGETS.iter().zip(&targets) {
                let bounds = Bounds::new(
                    point(target.x - px(5.), target.y - px(5.)),
                    size(px(10.), px(10.)),
                );
                window.paint_quad(gpui::outline(
                    bounds,
                    c(*color).opacity(0.72),
                    BorderStyle::Solid,
                ));
            }
            if let Some(index) = view.constrained {
                let hue = view.points[index].angle;
                stroke(
                    window,
                    &[along(hue, g.zero_ring), along(hue, g.scope_radius)],
                    1.,
                    style.vectorscope_graph,
                    Some(&[px(3.), px(3.)]),
                );
            }
            for (index, p) in view.points.iter().enumerate() {
                let pos = g.point_position(*p);
                let width = if index == view.active { 2.25 } else { 1.75 };
                circle(
                    window,
                    at(pos.x, pos.y),
                    5.5 + width / 2.,
                    view.colors[index],
                    width,
                    style.vectorscope_point_stroke,
                );
            }
        },
        on_down,
    )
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

/// Color balance wheel with a draggable puck.
pub fn color_wheel(
    view: ColorWheelView,
    style: Style,
    on_down: OnDown,
) -> Canvas<Hitbox> {
    interactive_canvas(
        CursorStyle::Crosshair,
        move |bounds, window, _| {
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
        },
        on_down,
    )
}
