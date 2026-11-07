//! Editor: the viewport (port of `Viewport.tsx`) next to the inspector.
//!
//! One `canvas` element paints the world grid, every artboard (backdrop and
//! preview tiles clipped to its frame) and the overlays, and owns pointer
//! input for the viewport; floating chrome (artboard titles, tool bar, zoom
//! pill, overlay elements) are children laid over it.

use gpui::{
    canvas, div, prelude::*, px, App, BorderStyle, Bounds, CursorStyle, DispatchPhase, Entity,
    Hitbox, HitboxBehavior, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels,
    ScrollEvent, Window,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{h_flex, Icon, Selectable, Sizable};
use shade_canvas::grid::{world_grid_lines, GridLevel};
use shade_canvas::types::{Point, Rect, WorldTransform};
use shade_canvas::view::rect_union;

use crate::canvas::{pointer, Artboard, Gesture, Tool};
use crate::overlays::anchor::{anchor, Placement};
use crate::overlays::{rgba, OverlayView, OVERLAYS};
use crate::store::{Preview, Store};
use crate::theme::{radius, spacing, Style};
use crate::views::inspector::Inspector;
use crate::views::layer_controls::LayerControls;

pub const ICON_SELECT: &[u8] = include_bytes!("../../assets/icons/tool-select.svg");
pub const ICON_CROP: &[u8] = include_bytes!("../../assets/icons/tool-crop.svg");
pub const ICON_TRANSFORM: &[u8] = include_bytes!("../../assets/icons/tool-transform.svg");
pub const ICON_TEXT: &[u8] = include_bytes!("../../assets/icons/tool-text.svg");
pub const ICON_BRUSH: &[u8] = include_bytes!("../../assets/icons/tool-brush.svg");
pub const ICON_GRADIENT: &[u8] = include_bytes!("../../assets/icons/tool-gradient.svg");

pub const TOOLS: [(Tool, &str, &[u8], &str); 6] = [
    (Tool::Select, "tool-select", ICON_SELECT, "Select"),
    (Tool::Crop, "tool-crop", ICON_CROP, "Crop: drag the frame handles"),
    (Tool::Transform, "tool-transform", ICON_TRANSFORM, "Transform: move, scale (shift keeps aspect) and rotate the image"),
    (Tool::Text, "tool-text", ICON_TEXT, "Text: click to add, click existing text to edit"),
    (Tool::Brush, "tool-brush", ICON_BRUSH, "Mask brush: paint a mask on the selected layer, Alt to erase"),
    (Tool::Gradient, "tool-gradient", ICON_GRADIENT, "Gradient mask: add a linear or radial mask to the selected layer"),
];

pub const ARTBOARD_CHIP_HEIGHT: f32 = 24.;
pub const ARTBOARD_TITLE_MAX_WIDTH: f64 = 220.;
pub const ARTBOARD_CHROME_GAP: f64 = 4.;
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

pub fn render(
    entity: &Entity<Store>,
    state: &Store,
    inspector: Entity<Inspector>,
    layer_controls: Entity<LayerControls>,
    cx: &App,
) -> impl IntoElement {
    let style = *cx.global::<Style>();
    let view = state.overlay_view();
    let mut stage = div()
        .id("editor-viewport")
        .relative()
        .flex_1()
        .h_full()
        .min_w_0()
        .overflow_hidden()
        .bg(style.canvas_bg)
        .child(stage_canvas(entity.clone()).absolute().size_full());
    if let Some(view) = view {
        stage = stage
            .children(artboard_chrome(entity, state, &view, &style))
            .children(
                OVERLAYS
                    .iter()
                    .flat_map(|overlay| overlay.elements(state, &view, entity, cx)),
            )
            .child(layer_controls);
    }
    if state.opening && view.is_none() {
        stage = stage.child(
            div()
                .absolute()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(style.text_faint)
                .child("Opening…"),
        );
    }
    stage = stage
        .children(zoom_pill(entity, state))
        .child(tool_bar(entity, state, &style));
    h_flex().size_full().child(stage).child(inspector)
}

/// Floating pill at the bottom center choosing the viewport tool.
pub fn tool_bar(entity: &Entity<Store>, state: &Store, style: &Style) -> impl IntoElement {
    let tool = state.canvas.tool;
    div()
        .absolute()
        .bottom(spacing::XS2)
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            h_flex()
                .id("viewport-tools")
                .occlude()
                .gap(px(2.))
                .p(px(4.))
                .rounded(radius::MD)
                .border_1()
                .border_color(gpui::hsla(0., 0., 1., 0.1))
                .bg(gpui::hsla(0., 0., 0., 0.55))
                .text_color(style.text)
                .children(TOOLS.map(|(kind, id, icon, tooltip)| {
                    let target = entity.clone();
                    Button::new(id)
                        .ghost()
                        .small()
                        .icon(Icon::default().data(icon))
                        .selected(tool == kind)
                        .tooltip(tooltip)
                        .on_click(move |_, _, cx| target.update(cx, |s, cx| s.set_tool(kind, cx)))
                })),
        )
}

/// "Zoom N%" chip at the top right while not at fit; click to fit. A dark
/// translucent backdrop keeps it readable over bright images (`Viewport.tsx`).
pub fn zoom_pill(entity: &Entity<Store>, state: &Store) -> Option<impl IntoElement> {
    let zoom = state.viewport.camera.zoom;
    if state.overlay_view().is_none() || (zoom - 1.0).abs() < 0.001 {
        return None;
    }
    let percent = state.zoom_percent()?;
    let target = entity.clone();
    let white = |alpha| gpui::hsla(0., 0., 1., alpha);
    let black = |alpha| gpui::hsla(0., 0., 0., alpha);
    Some(
        h_flex()
            .id("zoom-indicator")
            .occlude()
            .absolute()
            .top(spacing::XS2)
            .right(spacing::XS2)
            .gap(spacing::XS4)
            .px(spacing::XS3)
            .py(spacing::XS4)
            .rounded(radius::FULL)
            .border_1()
            .border_color(white(0.1))
            .bg(black(0.5))
            .hover(|s| s.border_color(white(0.2)).bg(black(0.6)))
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(white(0.75))
            .child("ZOOM")
            .child(div().text_color(white(0.35)).child(format!("{percent}%")))
            .on_click(move |_, _, cx| target.update(cx, |s, cx| s.fit_view(cx))),
    )
}

/// Title chip (drag to move, click to select) and close button above every artboard.
pub fn artboard_chrome(entity: &Entity<Store>, state: &Store, view: &OverlayView, style: &Style) -> Vec<gpui::AnyElement> {
    let mut chrome = Vec::new();
    for artboard in &state.canvas.artboards {
        let selected = state.canvas.selected_artboard == Some(artboard.id);
        let frame = match selected {
            true => state.draft_frame().expect("selected artboard has a frame"),
            false => artboard.frame,
        };
        // Anchor in the selected artboard's local space.
        let local = Rect {
            x: frame.x + artboard.world.x - view.artboard.x,
            y: frame.y + artboard.world.y - view.artboard.y,
            ..frame
        };
        let title_width = ARTBOARD_TITLE_MAX_WIDTH.min(
            frame.width * view.transform.scale - f64::from(ARTBOARD_CHIP_HEIGHT) - ARTBOARD_CHROME_GAP,
        );
        let id = artboard.id;
        let offset = Point { x: 0.0, y: -6.0 };
        if title_width > 0.0 {
            let target = entity.clone();
            let (bg, fg) = match selected {
                true => (style.button_fill_base, style.button_text_base),
                false => (style.surface_header, style.text_muted),
            };
            let title = div()
                .id(("artboard-title", id as usize))
                .occlude()
                .h(px(ARTBOARD_CHIP_HEIGHT))
                .max_w(px(title_width as f32))
                .px(spacing::XS5)
                .flex()
                .items_center()
                .rounded(radius::SM)
                .border_1()
                .border_color(style.border)
                .bg(bg)
                .text_color(fg)
                .text_size(px(11.))
                .cursor(CursorStyle::OpenHand)
                // `min_w_0` lets the text shrink to the chip so it ellipsizes.
                .child(div().min_w_0().truncate().child(artboard.title.clone()))
                .on_mouse_down(gpui::MouseButton::Left, move |event, _, cx| {
                    cx.stop_propagation();
                    target.update(cx, |s, _| s.begin_artboard_drag(id, point(event.position)));
                });
            chrome.push(anchor(view, local, Placement::TOP_LEFT, offset, title));
        }
        let target = entity.clone();
        let close = div()
            .id(("artboard-close", id as usize))
            .occlude()
            .size(px(ARTBOARD_CHIP_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::SM)
            .border_1()
            .border_color(style.border)
            .bg(style.surface_header)
            .text_color(style.text_muted)
            .hover(|s| s.text_color(style.text))
            .cursor_pointer()
            .text_size(px(11.))
            .child("x")
            .on_click(move |_, _, cx| target.update(cx, |s, cx| s.close_artboard(id, cx)));
        chrome.push(anchor(view, local, Placement::TOP_RIGHT, offset, close));
    }
    chrome
}

/// The painted viewport: grid, artboards, overlays; plus its pointer input.
pub fn stage_canvas(store: Entity<Store>) -> gpui::Canvas<Hitbox> {
    let sink = store.clone();
    canvas(
        move |bounds, window, cx| {
            let scale = window.scale_factor();
            sink.update(cx, |s, cx| s.set_viewport_bounds(bounds, scale, cx));
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |bounds, hitbox, window, cx| {
            paint_stage(&store, bounds, window, cx);
            listen(&store, &hitbox, window);
            let state = store.read(cx);
            if let Some(cursor) = cursor(state) {
                window.set_cursor_style(cursor, &hitbox);
            }
        },
    )
}

pub fn cursor(state: &Store) -> Option<CursorStyle> {
    match &state.canvas.gesture {
        Some(Gesture::Pan { moved: true, .. }) | Some(Gesture::MoveArtboard { moved: true, .. }) => {
            return Some(CursorStyle::ClosedHand)
        }
        Some(_) => return None,
        None => {}
    }
    let view = state.overlay_view()?;
    let hover = state.canvas.hover?;
    OVERLAYS
        .iter()
        .find_map(|overlay| overlay.cursor(state, &view, hover))
}

pub fn paint_stage(store: &Entity<Store>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let state = store.read(cx);
    let Some(view) = state.overlay_view() else {
        return;
    };
    let style = *cx.global::<Style>();
    for level in world_grid_lines(view.transform, view.screen, &GRID_LEVELS) {
        let color = rgba(level.color);
        let width = px(level.line_width as f32);
        for x in level.xs {
            let origin = view.window(Point { x: x - 0.5, y: 0.0 });
            window.paint_quad(gpui::fill(Bounds::new(origin, gpui::size(width, bounds.size.height)), color));
        }
        for y in level.ys {
            let origin = view.window(Point { x: 0.0, y: y - 0.5 });
            window.paint_quad(gpui::fill(Bounds::new(origin, gpui::size(bounds.size.width, width)), color));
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
            true => rect_union(frame, Rect { x: 0.0, y: 0.0, width: artboard.width, height: artboard.height }),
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
    for overlay in OVERLAYS {
        overlay.paint(state, &view, window, cx);
    }
}

pub fn paint_tile(window: &mut Window, view: &OverlayView, artboard: &Artboard, tile: &Preview, clip: Bounds<Pixels>) {
    let placed = view.window_bounds(screen_rect(view.transform, artboard, tile.region));
    window
        .paint_image(clip, placed, (0.).into(), tile.image.clone(), 0, false)
        .expect("failed to paint preview tile");
}

/// Artboard-local rect -> viewport-local rect.
pub fn screen_rect(transform: WorldTransform, artboard: &Artboard, rect: Rect) -> Rect {
    let top_left = transform.world_to_screen(Point {
        x: rect.x + artboard.world.x,
        y: rect.y + artboard.world.y,
    });
    Rect {
        x: top_left.x,
        y: top_left.y,
        width: rect.width * transform.scale,
        height: rect.height * transform.scale,
    }
}

/// Route window mouse events to the store: presses over the viewport, and
/// moves / releases anywhere while a gesture runs.
pub fn listen(store: &Entity<Store>, hitbox: &Hitbox, window: &mut Window) {
    let (target, area) = (store.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && area.is_hovered(window) {
            target.update(cx, |s, cx| {
                let p = pointer(s, event.position, event.button, event.modifiers, event.click_count);
                s.pointer_down(p, cx)
            });
        }
    });
    let (target, area) = (store.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let hovered = area.is_hovered(window);
        target.update(cx, |s, cx| {
            if s.canvas.gesture.is_some() || hovered {
                let button = event.pressed_button.unwrap_or(gpui::MouseButton::Left);
                let p = pointer(s, event.position, button, event.modifiers, 0);
                s.pointer_move(p, cx);
            } else {
                s.pointer_left(cx);
            }
        });
    });
    let target = store.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            target.update(cx, |s, cx| {
                let p = pointer(s, event.position, event.button, event.modifiers, event.click_count);
                s.pointer_up(p, cx)
            });
        }
    });
    let (target, area) = (store.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !area.should_handle_scroll(window) {
            return;
        }
        let delta = event.delta.pixel_delta(window.line_height());
        let zoom = event.modifiers.platform || event.modifiers.control;
        let precise = event.delta.precise();
        target.update(cx, |s, cx| s.scroll(point(event.position), point(delta), precise, zoom, cx));
    });
    let (target, area) = (store.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && area.is_hovered(window) {
            target.update(cx, |s, cx| s.pinch(point(event.position), f64::from(event.delta), cx));
        }
    });
}

pub fn point(position: gpui::Point<gpui::Pixels>) -> Point {
    Point {
        x: f64::from(f32::from(position.x)),
        y: f64::from(f32::from(position.y)),
    }
}
