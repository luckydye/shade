//! Brush mask painting (shade-web `use-brush-overlay.ts`, Viewport.tsx brush
//! gesture, `brush-cursor.ts`): red coverage overlay, the strokes painted
//! since it was fetched, and the cursor circle at `canvas.hover`. Alt
//! inverts the erase toggle for the stroke. The size / softness / erase
//! controls live in `views/layer_controls.rs` (they own slider state).

use gpui::{
    hsla, px, App, BorderStyle, Context, CursorStyle, FillOptions, Hsla, PathBuilder,
    PathStyle, Window,
};
use shade_canvas::freehand::{freehand_outline, FreehandOutline, FreehandStroke};
use shade_canvas::types::{Point, Rect};

use super::{disc, ring, Overlay, OverlayView, Pointer};
use crate::layer_tools::{MASK_OVERLAY_ALPHA, MASK_OVERLAY_BGRA};
use crate::store::Store;

pub struct BrushOverlay;

pub fn paint_color(erase: bool) -> Hsla {
    if erase {
        return hsla(0., 0., 0.1, MASK_OVERLAY_ALPHA);
    }
    let [b, g, r] = MASK_OVERLAY_BGRA;
    gpui::Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: MASK_OVERLAY_ALPHA,
    }
    .into()
}

impl Overlay for BrushOverlay {
    fn pointer_down(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) -> bool {
        if !store.brush_active() {
            return false;
        }
        let erase = pointer.modifiers.alt != store.layer_tools.brush.erase;
        store.begin_stroke(view, pointer.position, erase, cx);
        true
    }

    fn pointer_move(
        &self,
        store: &mut Store,
        view: &OverlayView,
        pointer: &Pointer,
        cx: &mut Context<Store>,
    ) {
        store.extend_stroke(view, pointer.position, cx);
    }

    fn pointer_up(
        &self,
        store: &mut Store,
        _: &OverlayView,
        _: &Pointer,
        cx: &mut Context<Store>,
    ) {
        store.end_stroke(cx);
    }

    fn cursor(&self, store: &Store, _: &OverlayView, _: Point) -> Option<CursorStyle> {
        store.brush_active().then_some(CursorStyle::Crosshair)
    }

    fn paint(&self, store: &Store, view: &OverlayView, window: &mut Window, _: &App) {
        if !store.brush_active() {
            return;
        }
        let tools = &store.layer_tools;
        if let Some(overlay) = &tools.mask_overlay {
            let (w, h) = store.canvas_size();
            let bounds = view.window_bounds(view.rect_to_screen(Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(w),
                height: f64::from(h),
            }));
            window
                .paint_image(bounds, bounds, (0.).into(), overlay.image.clone(), 0, false)
                .expect("failed to paint the brush mask overlay");
        }
        let live = tools.stroke.as_ref().map(|s| (s.builder.stroke(), s.erase));
        let finished = tools.finished_strokes.iter().map(|(s, e)| (s, *e));
        for (stroke, erase) in finished.chain(live.iter().map(|(s, e)| (s, *e))) {
            paint_stroke(view, stroke, erase, window);
        }
        if let Some(hover) = store.canvas.hover {
            let r = (f64::from(tools.brush.radius) * view.transform.scale).max(2.0);
            ring(
                view,
                hover,
                r,
                3.0,
                hsla(0., 0., 0., 0.4),
                BorderStyle::Solid,
                window,
            );
            ring(
                view,
                hover,
                r,
                1.5,
                hsla(0., 0., 1., 0.85),
                BorderStyle::Solid,
                window,
            );
            disc(view, hover, 1.5, hsla(0., 0., 1., 0.9), window);
        }
    }
}

pub fn paint_stroke(
    view: &OverlayView,
    stroke: &FreehandStroke,
    erase: bool,
    window: &mut Window,
) {
    let Some(outline) =
        freehand_outline(&stroke.path, view.artboard_transform(), &stroke.style)
    else {
        return;
    };
    // Non-zero: the ribbon crosses itself on tight turns and its round caps
    // overlap it. Even-odd (gpui's default) turns every overlap into a hole.
    let mut path =
        PathBuilder::fill().with_style(PathStyle::Fill(FillOptions::non_zero()));
    let at = |x: f64, y: f64| view.window(Point { x, y });
    let circle = |path: &mut PathBuilder, x: f64, y: f64, r: f64| {
        let r = r.max(0.5);
        let radii = gpui::point(px(r as f32), px(r as f32));
        path.move_to(at(x + r, y));
        // Same winding as the ribbon, so the caps union with it under non-zero.
        path.arc_to(radii, px(0.), false, false, at(x - r, y));
        path.arc_to(radii, px(0.), false, false, at(x + r, y));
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
                .map(|p| at(p.x, p.y))
                .collect();
            path.add_polygon(&points, true);
            circle(&mut path, start.x, start.y, start.width / 2.0);
            circle(&mut path, end.x, end.y, end.width / 2.0);
        }
    }
    window.paint_path(
        path.build().expect("brush stroke path is valid"),
        paint_color(erase),
    );
}
