//! Controls shared by the apps: the bar slider's look, the color balance
//! wheel and the drawing helpers it uses. Each app sizes them and drives
//! them with its own input (mouse on desktop, touch on mobile).

use std::sync::Arc;

use gpui::{
    div, point, prelude::*, px, quad, relative, size, AnyElement, BorderStyle, Bounds,
    Div, Hsla, PathBuilder, Pixels, RenderImage, SharedString, Stateful, Window,
};
use gpui_component::h_flex;
use shade_canvas::scope::WheelGeometry;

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
