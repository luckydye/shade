//! The painted stage: world grid, artboards with their preview tiles, the
//! dragged-in drop preview and the overlays. Each app hosts it in its own
//! canvas element and routes its own input to the store.

use gpui::{px, App, BorderStyle, Bounds, Entity, Pixels, Window};
use shade_canvas::grid::{world_grid_lines, GridLevel};
use shade_canvas::types::{Point, Rect, WorldTransform};

use crate::canvas::{Artboard, Tool};
use crate::overlays::{rgba, OverlayView, OVERLAYS};
use crate::store::{Preview, Store};
use crate::theme::{self, Style, ACCENT};

/// World grid: a coarse and a fine level, each shown while its lines are
/// at least 16 screen pixels apart.
pub const GRID_LEVELS: [GridLevel; 2] = [
    GridLevel {
        size: 512.0,
        color: [1.0, 1.0, 1.0, 0.06],
        line_width: 1.0,
        min_screen_spacing: Some(16.0),
        max_screen_spacing: None,
    },
    GridLevel {
        size: 64.0,
        color: [1.0, 1.0, 1.0, 0.03],
        line_width: 1.0,
        min_screen_spacing: Some(16.0),
        max_screen_spacing: None,
    },
];

/// Paint the stage into `bounds` (window pixels).
pub fn paint_stage(
    store: &Entity<Store>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let state = store.read(cx);
    let Some(view) = state.overlay_view() else {
        return;
    };
    let style = *cx.global::<Style>();
    // The grid covers the whole stage, also behind the panels: lay it out
    // for the stage rather than the viewport area.
    let (left, top) = (
        f64::from(f32::from(bounds.origin.x)) - view.origin.x,
        f64::from(f32::from(bounds.origin.y)) - view.origin.y,
    );
    let stage = WorldTransform {
        dx: view.transform.dx - left,
        dy: view.transform.dy - top,
        ..view.transform
    };
    let stage_size = shade_canvas::types::Size {
        width: f64::from(f32::from(bounds.size.width)),
        height: f64::from(f32::from(bounds.size.height)),
    };
    for level in world_grid_lines(stage, stage_size, &GRID_LEVELS) {
        let color = rgba(level.color);
        let width = px(level.line_width as f32);
        for x in level.xs {
            let origin =
                gpui::point(bounds.origin.x + px((x - 0.5) as f32), bounds.origin.y);
            window.paint_quad(gpui::fill(
                Bounds::new(origin, gpui::size(width, bounds.size.height)),
                color,
            ));
        }
        for y in level.ys {
            let origin =
                gpui::point(bounds.origin.x, bounds.origin.y + px((y - 0.5) as f32));
            window.paint_quad(gpui::fill(
                Bounds::new(origin, gpui::size(bounds.size.width, width)),
                color,
            ));
        }
    }
    for artboard in &state.canvas.artboards {
        let selected = state.canvas.selected_artboard == Some(artboard.id);
        let frame = match selected {
            true => state.draft_frame().expect("selected artboard has a frame"),
            false => artboard.frame,
        };
        // The crop tool shows the whole source (dimmed outside the frame).
        let clip = match selected && state.canvas.tool == Tool::Crop {
            true => state.crop_view_bounds(frame),
            false => frame,
        };
        let clip_bounds = view.window_bounds(screen_rect(view.transform, artboard, clip));
        let preview = selected.then_some(state.preview.as_ref()).flatten();
        if artboard.backdrop.is_none() && preview.is_none() {
            window.paint_quad(gpui::fill(clip_bounds, style.surface_inactive));
        }
        for tile in artboard.backdrop.iter().chain(preview) {
            paint_tile(window, &view, artboard, tile, clip_bounds);
        }
        window.paint_quad(gpui::outline(
            view.window_bounds(screen_rect(view.transform, artboard, frame)),
            gpui::hsla(0., 0., 148. / 255., 0.7),
            BorderStyle::Solid,
        ));
    }
    // A picture dragged in: its thumbnail at the size and place it will open with.
    if let Some(preview) = state
        .canvas
        .drop_preview
        .as_ref()
        .filter(|_| cx.has_active_drag())
    {
        if let (Some(image), Some((width, height))) = (
            state.thumbnail_of(&preview.path),
            state.drop_preview_size(&preview.path),
        ) {
            let top_left = view.transform.world_to_screen(Point {
                x: preview.at.x - width / 2.,
                y: preview.at.y - height / 2.,
            });
            let scale = view.transform.scale;
            let bounds = view.window_bounds(Rect {
                x: top_left.x,
                y: top_left.y,
                width: width * scale,
                height: height * scale,
            });
            window
                .paint_image(bounds, bounds, (0.).into(), image, 0, false)
                .expect("failed to paint the drop preview");
            window.paint_quad(gpui::outline(
                bounds,
                theme::c(ACCENT),
                BorderStyle::Solid,
            ));
        }
    }
    for overlay in OVERLAYS {
        overlay.paint(state, &view, window, cx);
    }
}

pub fn paint_tile(
    window: &mut Window,
    view: &OverlayView,
    artboard: &Artboard,
    tile: &Preview,
    clip: Bounds<Pixels>,
) {
    let placed = view.window_bounds(screen_rect(view.transform, artboard, tile.region));
    window
        .paint_image(clip, placed, (0.).into(), tile.image.clone(), 0, false)
        .expect("failed to paint preview tile");
}

/// Artboard-local rect -> viewport-local rect.
pub fn screen_rect(transform: WorldTransform, artboard: &Artboard, rect: Rect) -> Rect {
    let world = artboard.to_world(rect);
    let top_left = transform.world_to_screen(Point {
        x: world.x,
        y: world.y,
    });
    Rect {
        x: top_left.x,
        y: top_left.y,
        width: world.width * transform.scale,
        height: world.height * transform.scale,
    }
}
