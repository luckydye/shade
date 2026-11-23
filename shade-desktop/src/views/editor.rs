//! Editor: the viewport (port of `Viewport.tsx`) next to the inspector.
//!
//! One `canvas` element paints the world grid, every artboard (backdrop and
//! preview tiles clipped to its frame) and the overlays, and owns pointer
//! input for the viewport; floating chrome (artboard titles, tool bar, zoom
//! pill, overlay elements) are children laid over it.

use gpui::{
    canvas, div, prelude::*, px, App, Bounds, CursorStyle, DispatchPhase, Edges, Entity, ExternalPaths,
    Hitbox, HitboxBehavior, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent,
    Pixels, ScrollEvent, StyleRefinement, Window,
};
use gpui_component::rating::Rating;
use gpui_component::spinner::Spinner;
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, Icon, IconName, Sizable, Size};
use shade_gpui::canvas_math::types::{Point, WorldTransform};

use crate::views::inspector::{
    Inspector, InspectorDock, BOTTOM_DOCK_HEIGHT_PX, INSPECTOR_WIDTH, INSPECTOR_WIDTH_PX,
    PANEL_INSET, PANEL_INSET_PX,
};
use crate::views::layer_controls::LayerControls;
use crate::views::library::AMBER;
use crate::views::media_strip::{MediaStrip, STRIP_WIDTH};
use shade_gpui::canvas::{point, pointer, Gesture, Tool};
use shade_gpui::icons::{
    ICON_BRUSH, ICON_COMPARE, ICON_CROP, ICON_GRADIENT, ICON_SELECT, ICON_SUBJECT, ICON_TEXT,
};
use shade_gpui::media::DraggedMedia;
use shade_gpui::overlays::anchor::{anchor_at, Placement};
use shade_gpui::overlays::OVERLAYS;
use shade_gpui::stage::{paint_stage, screen_rect};
use shade_gpui::store::Store;
use shade_gpui::theme::{self, radius, spacing, Style, ACCENT};

pub type ToolEntry = (Tool, &'static str, &'static [u8], &'static str);

/// Viewport tools, grouped by kind; each group is one block of the tool bar.
pub const TOOL_GROUPS: [&[ToolEntry]; 3] = [
    &[
        (Tool::Select, "tool-select", ICON_SELECT, "Select"),
        (
            Tool::Crop,
            "tool-crop",
            ICON_CROP,
            "Crop: drag the frame handles, drag just outside the frame to rotate",
        ),
    ],
    &[(
        Tool::Text,
        "tool-text",
        ICON_TEXT,
        "Text: click to add, click existing text to edit",
    )],
    &[
        (
            Tool::Brush,
            "tool-brush",
            ICON_BRUSH,
            "Mask brush: paint a mask on the selected layer, Alt to erase",
        ),
        (
            Tool::Gradient,
            "tool-gradient",
            ICON_GRADIENT,
            "Gradient mask: add a linear or radial mask to the selected layer",
        ),
        (
            Tool::Subject,
            "tool-subject",
            ICON_SUBJECT,
            "Select subject: click the subject to mask, Alt-click to remove",
        ),
    ],
];

/// Side of a tool tile.
pub const TOOL_TILE: Pixels = px(32.);
/// Height of the floating tool bar: a tile plus the group's 1px border.
pub const TOOL_BAR_HEIGHT: Pixels = px(34.);
/// Bottom inset of the floating tool bar.
pub const TOOL_BAR_BOTTOM: Pixels = spacing::XS2;

/// Height of the titlebar sitting flush on an artboard's top edge.
pub const ARTBOARD_BAR_HEIGHT: f32 = 28.;
/// How far above an artboard its titlebar counts as hover.
pub const ARTBOARD_CHROME_REACH: f64 = ARTBOARD_BAR_HEIGHT as f64;

pub fn render(
    entity: &Entity<Store>,
    state: &Store,
    media_strip: Entity<MediaStrip>,
    inspector: Entity<Inspector>,
    dock: InspectorDock,
    layer_controls: Entity<LayerControls>,
    cx: &App,
) -> impl IntoElement {
    let style = *cx.global::<Style>();
    let insets = viewport_insets(dock);
    let view = state.overlay_view();
    let drop_store = entity.clone();
    let stage = div()
        .id("editor-viewport")
        .relative()
        // Pictures dragged in from the photo browser open beside the others.
        .border_2()
        .border_color(gpui::transparent_black())
        .drag_over::<DraggedMedia>(|stage, _, _, _| {
            stage.border_color(theme::c(ACCENT).opacity(0.7))
        })
        .on_drag_move::<DraggedMedia>({
            let store = entity.clone();
            move |event, _, cx| {
                let inside = event
                    .bounds
                    .contains(&event.event.position)
                    .then_some(event.event.position);
                let key = event.drag(cx).keys[0].clone();
                store.update(cx, |s, cx| s.drag_media_over(&key, inside, cx));
            }
        })
        .on_drop({
            let store = entity.clone();
            move |dragged: &DraggedMedia, window, cx| {
                let (keys, at) = (dragged.keys.clone(), window.mouse_position());
                store.update(cx, |s, cx| s.drop_media(&keys, at, cx));
            }
        })
        // Files from Finder and images from browsers are uploaded to the
        // library, then open where they were dropped.
        .drag_over::<ExternalPaths>(|stage, _, _, _| {
            stage.border_color(theme::c(ACCENT).opacity(0.7))
        })
        .on_drop(move |paths: &ExternalPaths, window, cx| {
            let (paths, at) = (paths.paths().to_vec(), window.mouse_position());
            drop_store.update(cx, |s, cx| s.drop_files(paths, at, cx));
        })
        .size_full()
        .overflow_hidden()
        .bg(style.canvas_bg)
        .child(stage_canvas(entity.clone(), insets).absolute().size_full());
    // Viewport-local chrome lives in the area between the panels, where the
    // viewport origin is (see `viewport_area`).
    let mut area = div()
        .absolute()
        .top(insets.top)
        .bottom(insets.bottom)
        .left(insets.left)
        .right(insets.right);
    // The artboards and their chrome are the canvas, not the open document:
    // they stay while another image loads.
    if let Some(transform) = state.world_transform() {
        area = area.children(artboard_chrome(entity, state, transform, &style));
    }
    // Editing overlays belong to the open document.
    if view.is_some() {
        area = area.child(layer_controls);
    }
    area = area
        .children(zoom_pill(entity, state, &style))
        .children(bypass_toggle(entity, state, &style))
        .child(tool_bar(entity, state, &style));
    // The canvas spans the window; the panels float over its sides. They are
    // cached: the canvas redraws at pointer rate, the panels only when they
    // are notified. In its own window the inspector is not drawn here.
    // Docked at the bottom it spans the stage, the media strip stops above it.
    let bottom_dock_height = px(BOTTOM_DOCK_HEIGHT_PX) + PANEL_INSET;
    let strip_bottom = match dock {
        InspectorDock::Bottom => bottom_dock_height,
        InspectorDock::Right | InspectorDock::Window { .. } => px(0.),
    };
    let inspector = match dock {
        InspectorDock::Right => Some(
            div().absolute().top_0().bottom_0().right_0().child(
                inspector.cached(
                    StyleRefinement::default()
                        .h_full()
                        .w(INSPECTOR_WIDTH + PANEL_INSET),
                ),
            ),
        ),
        InspectorDock::Bottom => Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(bottom_dock_height)
                .child(inspector.cached(StyleRefinement::default().size_full())),
        ),
        InspectorDock::Window { .. } => None,
    };
    stage
        .child(area)
        .child(
            div().absolute().top_0().bottom(strip_bottom).left_0().child(
                media_strip.cached(
                    StyleRefinement::default()
                        .h_full()
                        .w(PANEL_INSET + px(STRIP_WIDTH)),
                ),
            ),
        )
        .children(inspector)
}

/// Insets of the viewport area (fit, camera and pointer coordinates) from the
/// stage: the floating panels plus a gap, or just the gap where no panel is.
pub fn viewport_insets(dock: InspectorDock) -> Edges<Pixels> {
    let (right, bottom) = match dock {
        InspectorDock::Right => (INSPECTOR_WIDTH_PX + 2. * PANEL_INSET_PX, 0.),
        InspectorDock::Bottom => (PANEL_INSET_PX, BOTTOM_DOCK_HEIGHT_PX + PANEL_INSET_PX),
        InspectorDock::Window { .. } => (PANEL_INSET_PX, 0.),
    };
    Edges {
        top: px(0.),
        right: px(right),
        bottom: px(bottom),
        left: px(STRIP_WIDTH + 2. * PANEL_INSET_PX),
    }
}

/// The part of the stage `bounds` between the floating panels.
pub fn viewport_area(bounds: Bounds<Pixels>, insets: Edges<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        gpui::point(bounds.origin.x + insets.left, bounds.origin.y + insets.top),
        gpui::size(
            (bounds.size.width - insets.left - insets.right).max(px(1.)),
            (bounds.size.height - insets.top - insets.bottom).max(px(1.)),
        ),
    )
}

/// Tool bar at the bottom center choosing the viewport tool: one block of
/// flush tiles per tool group, the active tile highlighted like the view switch.
pub fn tool_bar(
    entity: &Entity<Store>,
    state: &Store,
    style: &Style,
) -> impl IntoElement {
    let tool = state.canvas.tool;
    let inner_radius = radius::MD - px(1.);
    div()
        .absolute()
        .bottom(TOOL_BAR_BOTTOM)
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            h_flex()
                .id("viewport-tools")
                .block_mouse_except_scroll()
                .gap(spacing::XS5)
                .children(TOOL_GROUPS.map(|group| {
                    let last = group.len() - 1;
                    h_flex()
                        .rounded(radius::MD)
                        .border_1()
                        .border_color(style.panel_border)
                        .bg(style.panel)
                        .shadow_lg()
                        .children(group.iter().enumerate().map(
                            |(i, &(kind, id, icon, tooltip))| {
                                let target = entity.clone();
                                let pending = kind == Tool::Subject
                                    && state.layer_tools.subject_pending;
                                div()
                                    .id(id)
                                    .size(TOOL_TILE)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .when(i == 0, |tile| tile.rounded_l(inner_radius))
                                    .when(i == last, |tile| tile.rounded_r(inner_radius))
                                    .when(i > 0, |tile| {
                                        tile.border_l_1().border_color(style.panel_border)
                                    })
                                    .map(|tile| match tool == kind {
                                        true => tile
                                            .bg(style.surface_active.opacity(1.4))
                                            .text_color(style.text),
                                        false => tile.text_color(style.text_muted).hover(
                                            |tile| {
                                                tile.bg(style.surface_hover)
                                                    .text_color(style.text)
                                            },
                                        ),
                                    })
                                    .child(if pending {
                                        Spinner::new()
                                            .with_size(Size::Small)
                                            .color(style.text)
                                            .into_any_element()
                                    } else {
                                        Icon::default()
                                            .data(icon)
                                            .size_4()
                                            .into_any_element()
                                    })
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(tooltip).build(window, cx)
                                    })
                                    .on_click(move |_, _, cx| {
                                        target.update(cx, |s, cx| s.set_tool(kind, cx))
                                    })
                            },
                        ))
                })),
        )
}

/// Before / after at the bottom right, a ghost button like the zoom label:
/// show the image without its adjustment layers (`\`). Aligned with the
/// tool bar.
pub fn bypass_toggle(
    entity: &Entity<Store>,
    state: &Store,
    style: &Style,
) -> Option<impl IntoElement> {
    state.overlay_view()?;
    let target = entity.clone();
    let on = state.canvas.bypass;
    let tooltip = if on {
        "Showing without adjustments (\\)"
    } else {
        "View without adjustments (\\)"
    };
    let style = *style;
    Some(
        div()
            .id("tool-bypass")
            .block_mouse_except_scroll()
            .absolute()
            .bottom(TOOL_BAR_BOTTOM)
            .right(spacing::XS2)
            .size(TOOL_BAR_HEIGHT)
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::LG)
            .cursor_pointer()
            .map(|button| match on {
                true => button
                    .bg(style.surface_active.opacity(1.4))
                    .text_color(style.text),
                false => button
                    .text_color(style.text_muted)
                    .hover(|button| button.bg(style.surface_hover).text_color(style.text)),
            })
            .child(Icon::default().data(ICON_COMPARE).size_4())
            .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
            .on_click(move |_, _, cx| target.update(cx, |s, cx| s.toggle_bypass(cx))),
    )
}

/// "Zoom N%" label at the bottom left while not at fit; click to fit.
/// Aligned with the tool bar.
pub fn zoom_pill(
    entity: &Entity<Store>,
    state: &Store,
    style: &Style,
) -> Option<impl IntoElement> {
    let zoom = state.viewport.camera.zoom;
    if state.overlay_view().is_none() || (zoom - 1.0).abs() < 0.001 {
        return None;
    }
    let percent = state.zoom_percent()?;
    let target = entity.clone();
    let style = *style;
    Some(
        h_flex()
            .id("zoom-indicator")
            .block_mouse_except_scroll()
            .absolute()
            .bottom(TOOL_BAR_BOTTOM)
            .left(spacing::XS2)
            .h(TOOL_BAR_HEIGHT)
            .gap(spacing::XS4)
            .px(spacing::XS3)
            .rounded(radius::LG)
            .hover(|s| s.bg(style.surface_hover))
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(style.text_muted)
            .child("ZOOM")
            .child(
                div()
                    .text_color(style.text_faint)
                    .child(format!("{percent}%")),
            )
            .tooltip(|window, cx| Tooltip::new("Fit to view").build(window, cx))
            .on_click(move |_, _, cx| target.update(cx, |s, cx| s.fit_view(cx))),
    )
}

/// Width of the five extra-small rating stars (12px icon + 2px padding each side).
pub const ARTBOARD_STARS_WIDTH: f64 = 5. * 16.;
/// Narrowest title worth showing; below it the bar drops the title.
pub const ARTBOARD_TITLE_MIN_WIDTH: f64 = 40.;

/// Which parts of an artboard titlebar fit its on-screen width. The close
/// button always shows; the stars need room to stay centered with a close
/// button's width on each side; the title needs its minimum in the left column.
pub struct ArtboardBarFit {
    pub title: bool,
    pub stars: bool,
}

pub fn artboard_bar_fit(width: f64, has_rating: bool) -> ArtboardBarFit {
    let gap = f64::from(f32::from(spacing::XS4));
    let close = f64::from(ARTBOARD_BAR_HEIGHT);
    let stars = has_rating && width >= ARTBOARD_STARS_WIDTH + 2. * (close + gap);
    // Width of the left column, after the padding and the gaps.
    let left = match stars {
        true => (width - ARTBOARD_STARS_WIDTH) * 0.5 - 2. * gap,
        false => width - close - 2. * gap,
    };
    ArtboardBarFit {
        title: left >= ARTBOARD_TITLE_MIN_WIDTH,
        stars,
    }
}

/// Titlebar (drag to move, click to select) with title, rating and close button on
/// every artboard: part of the canvas, so they show whatever is open.
pub fn artboard_chrome(
    entity: &Entity<Store>,
    state: &Store,
    transform: WorldTransform,
    style: &Style,
) -> Vec<gpui::AnyElement> {
    // Only the topmost artboard under the pointer (or under its chrome)
    // shows chrome, so overlapping pictures do not both sprout controls. A
    // dragged artboard keeps its chrome even when the pointer outruns it.
    let hovered = match &state.canvas.gesture {
        Some(Gesture::MoveArtboard { id, .. }) => Some(*id),
        _ => state.canvas.hover.and_then(|hover| {
            state
                .canvas
                .artboards
                .iter()
                .rev()
                .find(|artboard| {
                    let frame = match state.canvas.selected_artboard == Some(artboard.id)
                    {
                        true => {
                            state.draft_frame().expect("selected artboard has a frame")
                        }
                        false => artboard.frame,
                    };
                    let screen = screen_rect(transform, artboard, frame);
                    hover.x >= screen.x
                        && hover.x <= screen.x + screen.width
                        && hover.y >= screen.y - ARTBOARD_CHROME_REACH
                        && hover.y <= screen.y + screen.height
                })
                .map(|artboard| artboard.id)
        }),
    };
    let mut chrome = Vec::new();
    for artboard in &state.canvas.artboards {
        if hovered != Some(artboard.id) {
            continue;
        }
        let selected = state.canvas.selected_artboard == Some(artboard.id);
        let frame = match selected {
            true => state.draft_frame().expect("selected artboard has a frame"),
            false => artboard.frame,
        };
        // Anchor on the artboard's frame as it is on screen.
        let screen = screen_rect(transform, artboard, frame);
        let id = artboard.id;
        let fg = match selected {
            true => style.text,
            false => style.text_muted,
        };

        let target = entity.clone();
        let close = div()
            .id(("artboard-close", id as usize))
            .h_full()
            .w(px(ARTBOARD_BAR_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::SM)
            .text_color(style.text_muted)
            .hover(|s| s.bg(style.surface_hover).text_color(style.text))
            .cursor_pointer()
            .child(Icon::new(IconName::Close).size_3())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| {
                target.update(cx, |s, cx| s.close_artboard(id, cx))
            });

        let rating = state.image_rating(&artboard.path).map(|(rating, _)| rating);
        let fits = artboard_bar_fit(screen.width, rating.is_some());
        let stars = rating.filter(|_| fits.stars).map(|rating| {
            let target = entity.clone();
            let path = artboard.path.clone();
            div()
                .flex_shrink_0()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Rating::new(("artboard-rating-stars", id as usize))
                        .value(usize::from(rating.unwrap_or(0)))
                        .with_size(Size::XSmall)
                        .color(theme::c(AMBER))
                        .on_click(move |value, _, cx| {
                            let rating = u8::try_from(*value).expect("rating fits in u8");
                            target.update(cx, |s, cx| {
                                s.set_image_rating(
                                    &path,
                                    (rating > 0).then_some(rating),
                                    cx,
                                )
                            });
                        }),
                )
        });

        // Window-style titlebar: title | rating | close. The bar itself is the
        // drag handle; the outer columns share the remaining width equally so
        // the rating stays centered. It does not block the canvas hitbox, so
        // trackpad pan and pinch over it still reach the viewport; presses
        // stop propagating in the handlers below instead.
        let target = entity.clone();
        let bar = h_flex()
            .id(("artboard-bar", id as usize))
            .w(px(screen.width as f32))
            .h(px(ARTBOARD_BAR_HEIGHT))
            .pl(spacing::XS4)
            .gap(spacing::XS4)
            .rounded_t(radius::SM)
            .border_t_1()
            .border_l_1()
            .border_r_1()
            .border_color(style.border_subtle)
            .bg(style.surface_header)
            .text_color(fg)
            .text_size(px(11.))
            .overflow_hidden()
            .cursor(CursorStyle::OpenHand)
            // The left column stays (empty) without a title, keeping the
            // stars centered.
            .child(
                div()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .truncate()
                    .when(fits.title, |column| column.child(artboard.title.clone())),
            )
            .children(stars)
            .child(
                div()
                    .h_full()
                    .flex()
                    .justify_end()
                    .when(fits.stars, |column| column.flex_1().flex_basis(px(0.)))
                    .child(close),
            )
            .on_mouse_down(gpui::MouseButton::Left, move |event, _, cx| {
                cx.stop_propagation();
                target.update(cx, |s, _| s.begin_artboard_drag(id, point(event.position)));
            });
        chrome.push(
            anchor_at(
                Point {
                    x: screen.x,
                    y: screen.y,
                },
                Placement::TOP_LEFT.origin,
                bar,
            )
            .into_any_element(),
        );
    }
    chrome
}

/// The painted viewport: grid, artboards, overlays; plus its pointer input.
pub fn stage_canvas(store: Entity<Store>, insets: Edges<Pixels>) -> gpui::Canvas<Hitbox> {
    let sink = store.clone();
    canvas(
        move |bounds, window, cx| {
            let scale = window.scale_factor();
            sink.update(cx, |s, cx| {
                s.set_viewport_bounds(viewport_area(bounds, insets), scale, cx)
            });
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
        Some(Gesture::Pan { moved: true, .. })
        | Some(Gesture::MoveArtboard { moved: true, .. }) => {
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

/// Route window mouse events to the store: presses over the viewport, and
/// moves / releases anywhere while a gesture runs.
pub fn listen(store: &Entity<Store>, hitbox: &Hitbox, window: &mut Window) {
    let (target, area) = (store.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && area.is_hovered(window) {
            target.update(cx, |s, cx| {
                let p = pointer(
                    s,
                    event.position,
                    event.button,
                    event.modifiers,
                    event.click_count,
                );
                s.pointer_down(p, cx)
            });
        }
    });
    let target = store.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        target.update(cx, |s, cx| {
            // Track the pointer across the whole viewport, not just the canvas
            // hitbox: floating chrome blocks the hitbox, yet hovering it must
            // keep the chrome it belongs to visible.
            let local = s.local(point(event.position));
            let inside = local.x >= 0.
                && local.y >= 0.
                && local.x <= s.viewport.screen.width
                && local.y <= s.viewport.screen.height;
            if s.canvas.gesture.is_some() || inside {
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
                let p = pointer(
                    s,
                    event.position,
                    event.button,
                    event.modifiers,
                    event.click_count,
                );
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
        target.update(cx, |s, cx| {
            s.scroll(point(event.position), point(delta), precise, zoom, cx)
        });
    });
    let (target, area) = (store.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && area.is_hovered(window) {
            target.update(cx, |s, cx| {
                s.pinch(point(event.position), f64::from(event.delta), cx)
            });
        }
    });
}
