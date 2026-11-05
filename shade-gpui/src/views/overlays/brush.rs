//! Brush mask painting (shade-ui `use-brush-overlay.ts`, Viewport.tsx brush
//! gesture, `brush-cursor.ts`): red coverage overlay, the live stroke as a
//! path, the cursor circle and the size / softness / erase controls.

use gpui::{
    div, hsla, img, prelude::*, px, App, BorderStyle, Div, Entity, Hsla, ObjectFit, PathBuilder,
    Pixels, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::slider::{Slider, SliderState};
use gpui_component::{h_flex, Sizable};
use shade_canvas::freehand::{freehand_outline, FreehandOutline, FreehandStroke};
use shade_canvas::types::{Point, WorldTransform};

use super::gradient_mask::ring;
use super::to_window;
use crate::layer_tools::{MASK_OVERLAY_ALPHA, MASK_OVERLAY_BGRA};
use crate::store::Store;
use crate::theme::{spacing, Style};

pub fn paint_color(erase: bool) -> Hsla {
    if erase {
        hsla(0., 0., 0.1, MASK_OVERLAY_ALPHA)
    } else {
        let [b, g, r] = MASK_OVERLAY_BGRA;
        gpui::Rgba {
            r: f32::from(r) / 255.,
            g: f32::from(g) / 255.,
            b: f32::from(b) / 255.,
            a: MASK_OVERLAY_ALPHA,
        }
        .into()
    }
}

/// The brush mask's coverage, stretched over the canvas.
pub fn mask_overlay(state: &Store) -> Option<impl IntoElement> {
    let overlay = state.layer_tools.mask_overlay.as_ref().filter(|_| state.brush_active())?;
    let transform = state.world_transform()?;
    let (w, h) = state.canvas_size();
    let tl = transform.world_to_screen(Point { x: 0.0, y: 0.0 });
    Some(
        img(overlay.image.clone())
            .absolute()
            .left(px(tl.x as f32))
            .top(px(tl.y as f32))
            .w(px((f64::from(w) * transform.scale) as f32))
            .h(px((f64::from(h) * transform.scale) as f32))
            .object_fit(ObjectFit::Fill),
    )
}

/// Strokes painted since the overlay was last fetched, plus the live one.
pub fn paint_strokes(state: &Store, transform: WorldTransform, origin: gpui::Point<Pixels>, window: &mut Window) {
    if !state.brush_active() {
        return;
    }
    let tools = &state.layer_tools;
    let live = tools.stroke.as_ref().map(|s| (s.builder.stroke(), s.erase));
    for (stroke, erase) in tools.finished_strokes.iter().map(|(s, e)| (s, *e)).chain(live.iter().map(|(s, e)| (s, *e))) {
        paint_stroke(stroke, erase, transform, origin, window);
    }
}

pub fn paint_stroke(
    stroke: &FreehandStroke,
    erase: bool,
    transform: WorldTransform,
    origin: gpui::Point<Pixels>,
    window: &mut Window,
) {
    let Some(outline) = freehand_outline(&stroke.path, transform, &stroke.style) else {
        return;
    };
    let mut path = PathBuilder::fill();
    let circle = |path: &mut PathBuilder, x: f64, y: f64, r: f64| {
        let r = r.max(0.5);
        let at = |x: f64, y: f64| to_window(Point { x, y }, origin);
        let radii = gpui::point(px(r as f32), px(r as f32));
        path.move_to(at(x + r, y));
        path.arc_to(radii, px(0.), false, true, at(x - r, y));
        path.arc_to(radii, px(0.), false, true, at(x + r, y));
        path.close();
    };
    match outline {
        FreehandOutline::Dot(dot) => circle(&mut path, dot.x, dot.y, dot.width / 2.0),
        FreehandOutline::Ribbon {
            left,
            right,
            start,
            end,
        } => {
            let points: Vec<_> = left
                .iter()
                .chain(right.iter().rev())
                .map(|p| to_window(*p, origin))
                .collect();
            path.add_polygon(&points, true);
            circle(&mut path, start.x, start.y, start.width / 2.0);
            circle(&mut path, end.x, end.y, end.width / 2.0);
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, paint_color(erase));
    }
}

/// Brush footprint at the pointer: dark + white ring and a center dot.
pub fn paint_cursor(state: &Store, transform: WorldTransform, origin: gpui::Point<Pixels>, window: &mut Window) {
    if !state.brush_active() {
        return;
    }
    let Some(hover) = state.layer_tools.hover else {
        return;
    };
    let center = to_window(hover, origin);
    let r = px((f64::from(state.layer_tools.brush.radius) * transform.scale).max(2.0) as f32);
    ring(center, r, px(3.), hsla(0., 0., 0., 0.4), BorderStyle::Solid, window);
    ring(center, r, px(1.5), hsla(0., 0., 1., 0.85), BorderStyle::Solid, window);
    super::gradient_mask::disc(center, px(1.5), hsla(0., 0., 1., 0.9), window);
}

/// Floating pill at the canvas' top left (shade-ui mask controls).
pub fn pill(cx: &App) -> Div {
    let style = cx.global::<Style>();
    div()
        .absolute()
        .top(spacing::XS2)
        .left(spacing::XS2)
        .occlude()
        .flex()
        .items_center()
        .gap(spacing::XS4)
        .px(spacing::XS3)
        .py(spacing::XS5)
        .rounded_full()
        .border_1()
        .border_color(hsla(0., 0., 1., 0.1))
        .bg(hsla(0., 0., 0., 0.5))
        .text_color(style.text_muted)
}

pub fn controls(
    state: &Store,
    store: &Entity<Store>,
    radius: &Entity<SliderState>,
    softness: &Entity<SliderState>,
    cx: &App,
) -> Option<impl IntoElement> {
    if !state.brush_active() {
        return None;
    }
    let brush = &state.layer_tools.brush;
    let erase = brush.erase;
    let separator = || div().h(px(14.)).w(px(1.)).bg(hsla(0., 0., 1., 0.2));
    let labeled = |label: &'static str, value: String, slider: &Entity<SliderState>| {
        h_flex()
            .gap(spacing::XS5)
            .child(label)
            .child(div().w(px(150.)).child(Slider::new(slider)))
            .child(div().w(px(40.)).child(value))
    };
    let toggle_store = store.clone();
    Some(
        pill(cx)
            .child("Mask")
            .child(div().text_color(hsla(0., 0., 1., 0.35)).child("Brush"))
            .child(separator())
            .child(labeled("Size", format!("{}px", brush.radius.round()), radius))
            .child(separator())
            .child(labeled(
                "Softness",
                format!("{}%", (brush.softness * 100.).round()),
                softness,
            ))
            .child(separator())
            .child(
                Button::new("brush-erase")
                    .xsmall()
                    .label("Erase")
                    .tooltip("Erase (or hold Option while painting)")
                    .map(|b| if erase { b.primary() } else { b.ghost() })
                    .on_click(move |_, _, cx| {
                        toggle_store.update(cx, |s, cx| {
                            s.layer_tools.brush.erase = !erase;
                            cx.notify();
                        })
                    }),
            ),
    )
}
