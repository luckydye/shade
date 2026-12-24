//! Painted inspector controls: the slider track (`Slider.tsx`), the curve
//! editor (`CurveEditorBase.tsx`) and the HSL wheel / vectorscope
//! (`ColorWheel.tsx`). Each takes the data to draw plus a mouse-down
//! callback that receives the element bounds; dragging is driven by the
//! owner (`Inspector`).

use std::sync::Arc;

use gpui::{
    canvas, point, prelude::*, px, size, AnyElement, App, BorderStyle, Bounds, Canvas,
    CursorStyle, DispatchPhase, Div, Hitbox, HitboxBehavior, Hsla, MouseButton,
    MouseDownEvent, Pixels, RenderImage, SharedString, Stateful, Window,
};
use shade_gpui::canvas_math::scope::{
    build_wheel_lut, hue_to_scope_unit_vector, rgb_to_scope_vector, WheelGeometry,
    WheelPoint, SCOPE_TARGETS, SKIN_TONE_HUE,
};

use shade_gpui::theme::{c, Style, FONT_SIZE_SM};
pub use shade_gpui::widgets::{
    circle, fill_polygon, knob, paint_color_wheel, paint_curve, slider_track,
    slider_travel, stroke, ColorWheelGeometry, ColorWheelView, CurveView, SliderBar,
    CURVE_WELL_PADDING,
};

pub type OnDown = Box<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut App)>;

pub const SLIDER_HEIGHT: Pixels = px(24.);
pub const CURVE_HEIGHT: Pixels = px(120.);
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

/// Blender-style bar slider ([`slider_track`]) at the inspector's height;
/// presses go to `on_down` with the bounds as wide as the cap's travel, so
/// the cap's edge keeps up with the pointer.
pub fn slider_bar(
    id: impl Into<SharedString>,
    bar: SliderBar,
    label: AnyElement,
    value: AnyElement,
    style: Style,
    on_down: OnDown,
) -> Stateful<Div> {
    slider_track(id, bar, label, value, FONT_SIZE_SM, style)
        .h(SLIDER_HEIGHT)
        .child(
            interactive_canvas(
                CursorStyle::ResizeLeftRight,
                |_, _, _| {},
                Box::new(move |event, mut bounds, window, cx| {
                    bounds.size.width = slider_travel(bounds.size.width);
                    on_down(event, bounds, window, cx)
                }),
            )
            .absolute()
            .size_full(),
        )
}

/// Curve chart filling its well, whose padding takes presses too: the end
/// points' knobs reach into it. `on_down` receives the chart's bounds.
pub fn curve_editor(view: CurveView, style: Style, on_down: OnDown) -> Canvas<Hitbox> {
    interactive_canvas(
        CursorStyle::Crosshair,
        move |bounds, window, _| {
            paint_curve(bounds.inset(CURVE_WELL_PADDING), &view, style, window)
        },
        Box::new(move |event, bounds, window, cx| {
            on_down(event, bounds.inset(CURVE_WELL_PADDING), window, cx)
        }),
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
                knob(
                    window,
                    at(pos.x, pos.y),
                    5.5 + width / 2.,
                    view.colors[index],
                    width,
                    style.vectorscope_point_stroke,
                    style,
                );
            }
        },
        on_down,
    )
}

/// Color balance wheel with a draggable puck.
pub fn color_wheel(
    view: ColorWheelView,
    style: Style,
    on_down: OnDown,
) -> Canvas<Hitbox> {
    interactive_canvas(
        CursorStyle::Crosshair,
        move |bounds, window, _| paint_color_wheel(bounds, &view, style, window),
        on_down,
    )
}
