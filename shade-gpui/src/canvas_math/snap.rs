//! Edge / center snapping from `snap-guides.ts`. Guides are returned as data.

use super::transform::build_transform;
use super::types::{
    Artboard, Color, FitReference, Point, Rect, Size, ViewportCamera, WorldTransform,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

pub const SNAP_GUIDE_DISTANCE_EPSILON: f64 = 1e-6;
pub const DEFAULT_SNAP_RADIUS_PX: f64 = 96.0;
/// `rgba(96, 165, 250, 0.8)`
pub const DEFAULT_SNAP_GUIDE_COLOR: Color =
    [96.0 / 255.0, 165.0 / 255.0, 250.0 / 255.0, 0.8];
pub const DEFAULT_SNAP_GUIDE_LINE_WIDTH: f64 = 1.0;
pub const DEFAULT_SNAP_GUIDE_DASH: [f64; 2] = [4.0, 4.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapGuideAxis {
    X,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapGuideKind {
    Edge,
    Center,
    Custom,
}

impl SnapGuideKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edge => "edge",
            Self::Center => "center",
            Self::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapGuideSource {
    Artboard,
    Target,
}

impl SnapGuideSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Artboard => "artboard",
            Self::Target => "target",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapGuide {
    pub axis: SnapGuideAxis,
    pub value: f64,
    pub kind: SnapGuideKind,
    pub source: SnapGuideSource,
    pub source_id: String,
    pub label: Option<String>,
    /// Higher wins ties at equal distance (TS `priority ?? 0`).
    pub priority: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnapTarget {
    pub id: String,
    pub bounds: Rect,
    pub edges: bool,
    pub center: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct SnapGuideQuery<'a> {
    pub camera: ViewportCamera,
    pub screen: Size,
    pub fit: FitReference,
    pub artboards: &'a [Artboard],
    pub targets: &'a [SnapTarget],
    pub radius_px: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnapRectResult {
    pub dx: f64,
    pub dy: f64,
    pub guides: Vec<SnapGuide>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnapCandidate<'a> {
    pub delta: f64,
    pub guide: &'a SnapGuide,
    pub distance: f64,
}

pub fn push_rect_guides(
    guides: &mut Vec<SnapGuide>,
    rect: Rect,
    source: SnapGuideSource,
    source_id: &str,
    edges: bool,
    center: bool,
) {
    let mut push = |axis, value, kind, label: &str, priority| {
        guides.push(SnapGuide {
            axis,
            value,
            kind,
            source,
            source_id: source_id.to_string(),
            label: Some(label.to_string()),
            priority,
        })
    };
    if edges {
        push(SnapGuideAxis::X, rect.x, SnapGuideKind::Edge, "left", 0.0);
        push(
            SnapGuideAxis::X,
            rect.x + rect.width,
            SnapGuideKind::Edge,
            "right",
            0.0,
        );
        push(SnapGuideAxis::Y, rect.y, SnapGuideKind::Edge, "top", 0.0);
        push(
            SnapGuideAxis::Y,
            rect.y + rect.height,
            SnapGuideKind::Edge,
            "bottom",
            0.0,
        );
    }
    if center {
        push(
            SnapGuideAxis::X,
            rect.x + rect.width / 2.0,
            SnapGuideKind::Center,
            "center-x",
            1.0,
        );
        push(
            SnapGuideAxis::Y,
            rect.y + rect.height / 2.0,
            SnapGuideKind::Center,
            "center-y",
            1.0,
        );
    }
}

/// Visible world rect, padded by `radius_px` screen pixels on every side.
pub fn world_viewport_bounds(
    camera: ViewportCamera,
    screen: Size,
    fit: FitReference,
    radius_px: f64,
) -> Rect {
    let transform = build_transform(camera, screen, fit);
    let top_left = transform.screen_to_world(Point { x: 0.0, y: 0.0 });
    let bottom_right = transform.screen_to_world(Point {
        x: screen.width,
        y: screen.height,
    });
    let padding = radius_px / transform.scale;
    Rect {
        x: top_left.x - padding,
        y: top_left.y - padding,
        width: bottom_right.x - top_left.x + padding * 2.0,
        height: bottom_right.y - top_left.y + padding * 2.0,
    }
}

pub fn compute_snap_guides(query: &SnapGuideQuery) -> Vec<SnapGuide> {
    let bounds =
        world_viewport_bounds(query.camera, query.screen, query.fit, query.radius_px);
    let mut candidates = Vec::new();
    for artboard in query.artboards {
        push_rect_guides(
            &mut candidates,
            Rect {
                x: artboard.world_x,
                y: artboard.world_y,
                width: artboard.world_width(),
                height: artboard.world_height(),
            },
            SnapGuideSource::Artboard,
            &format!("artboard:{},{}", artboard.world_x, artboard.world_y),
            true,
            true,
        );
    }
    for target in query.targets {
        push_rect_guides(
            &mut candidates,
            target.bounds,
            SnapGuideSource::Target,
            &target.id,
            target.edges,
            target.center,
        );
    }
    candidates.retain(|guide| match guide.axis {
        SnapGuideAxis::X => {
            guide.value >= bounds.x && guide.value <= bounds.x + bounds.width
        }
        SnapGuideAxis::Y => {
            guide.value >= bounds.y && guide.value <= bounds.y + bounds.height
        }
    });
    candidates
}

pub fn snap_candidate_key(candidate: &SnapCandidate) -> String {
    let guide = candidate.guide;
    format!(
        "{}:{}:{}:{}",
        guide.source.as_str(),
        guide.source_id,
        guide.kind.as_str(),
        guide.label.as_deref().unwrap_or("")
    )
}

pub fn is_better_snap_candidate(
    candidate: &SnapCandidate,
    current: Option<&SnapCandidate>,
) -> bool {
    let Some(current) = current else { return true };
    if candidate.distance < current.distance - SNAP_GUIDE_DISTANCE_EPSILON {
        return true;
    }
    if candidate.distance > current.distance + SNAP_GUIDE_DISTANCE_EPSILON {
        return false;
    }
    if candidate.guide.priority != current.guide.priority {
        return candidate.guide.priority > current.guide.priority;
    }
    if (candidate.guide.value - current.guide.value).abs() > SNAP_GUIDE_DISTANCE_EPSILON {
        return candidate.guide.value < current.guide.value;
    }
    snap_candidate_key(candidate).cmp(&snap_candidate_key(current)) == Ordering::Less
}

/// Snap a moving rect's left/center/right and top/center/bottom to the
/// closest guide per axis within `threshold` world units.
pub fn snap_rect_to_guides(
    guides: &[SnapGuide],
    bounds: Rect,
    threshold: f64,
) -> SnapRectResult {
    let moving_x = [
        bounds.x,
        bounds.x + bounds.width * 0.5,
        bounds.x + bounds.width,
    ];
    let moving_y = [
        bounds.y,
        bounds.y + bounds.height * 0.5,
        bounds.y + bounds.height,
    ];
    let mut best_x: Option<SnapCandidate> = None;
    let mut best_y: Option<SnapCandidate> = None;

    for guide in guides {
        let (values, best) = match guide.axis {
            SnapGuideAxis::X => (&moving_x, &mut best_x),
            SnapGuideAxis::Y => (&moving_y, &mut best_y),
        };
        for value in values {
            let delta = guide.value - value;
            let distance = delta.abs();
            if distance > threshold {
                continue;
            }
            let candidate = SnapCandidate {
                delta,
                guide,
                distance,
            };
            if is_better_snap_candidate(&candidate, best.as_ref()) {
                *best = Some(candidate);
            }
        }
    }

    SnapRectResult {
        dx: best_x.as_ref().map_or(0.0, |c| c.delta),
        dy: best_y.as_ref().map_or(0.0, |c| c.delta),
        guides: best_x
            .into_iter()
            .chain(best_y)
            .map(|c| c.guide.clone())
            .collect(),
    }
}

/// Screen-space segment spanning the viewport for a guide.
pub fn snap_guide_screen_segment(
    guide: &SnapGuide,
    transform: WorldTransform,
    screen: Size,
) -> [Point; 2] {
    match guide.axis {
        SnapGuideAxis::X => {
            let x = guide.value * transform.scale + transform.dx;
            [
                Point { x, y: 0.0 },
                Point {
                    x,
                    y: screen.height,
                },
            ]
        }
        SnapGuideAxis::Y => {
            let y = guide.value * transform.scale + transform.dy;
            [Point { x: 0.0, y }, Point { x: screen.width, y }]
        }
    }
}
