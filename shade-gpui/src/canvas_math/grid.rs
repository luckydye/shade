//! Multi-level world grid from `grid.ts`, emitted as screen-space line specs.

use shade_lib::js_round;
use super::types::{Color, Point, Size, WorldTransform};

pub const DEFAULT_GRID_SIZE: f64 = 40.0;
/// `rgba(255,255,255,0.08)`
pub const DEFAULT_GRID_COLOR: Color = [1.0, 1.0, 1.0, 0.08];
pub const DEFAULT_GRID_LINE_WIDTH: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridLevel {
    /// Distance between lines in world units (1 = pixel grid).
    pub size: f64,
    pub color: Color,
    pub line_width: f64,
    /// Hide the level while its on-screen spacing is below this.
    pub min_screen_spacing: Option<f64>,
    /// Hide the level while its on-screen spacing is above this.
    pub max_screen_spacing: Option<f64>,
}

impl Default for GridLevel {
    fn default() -> Self {
        Self {
            size: DEFAULT_GRID_SIZE,
            color: DEFAULT_GRID_COLOR,
            line_width: DEFAULT_GRID_LINE_WIDTH,
            min_screen_spacing: None,
            max_screen_spacing: None,
        }
    }
}

/// Lines of one visible level. `xs` are vertical lines spanning `0..screen.height`,
/// `ys` horizontal lines spanning `0..screen.width`, pixel-snapped.
#[derive(Debug, Clone, PartialEq)]
pub struct GridLines {
    pub color: Color,
    pub line_width: f64,
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
}

pub fn snap_screen_line(value: f64, line_width: f64) -> f64 {
    js_round(value) + if line_width % 2.0 == 1.0 { 0.5 } else { 0.0 }
}

pub fn world_grid_lines(
    transform: WorldTransform,
    screen: Size,
    levels: &[GridLevel],
) -> Vec<GridLines> {
    let top_left = transform.screen_to_world(Point { x: 0.0, y: 0.0 });
    let bottom_right = transform.screen_to_world(Point {
        x: screen.width,
        y: screen.height,
    });
    let (min_x, max_x) = (
        top_left.x.min(bottom_right.x),
        top_left.x.max(bottom_right.x),
    );
    let (min_y, max_y) = (
        top_left.y.min(bottom_right.y),
        top_left.y.max(bottom_right.y),
    );

    levels
        .iter()
        .filter(|level| {
            let spacing = level.size * transform.scale;
            level.size > 0.0
                && level.min_screen_spacing.is_none_or(|min| spacing >= min)
                && level.max_screen_spacing.is_none_or(|max| spacing <= max)
        })
        .map(|level| {
            // Accumulate like the TS loop (`x += size`) so float drift matches.
            let lines = |min: f64, max: f64, origin: f64| {
                let end = (max / level.size).ceil() * level.size;
                let mut value = (min / level.size).floor() * level.size;
                let mut out = Vec::new();
                while value <= end {
                    out.push(snap_screen_line(
                        value * transform.scale + origin,
                        level.line_width,
                    ));
                    value += level.size;
                }
                out
            };
            GridLines {
                color: level.color,
                line_width: level.line_width,
                xs: lines(min_x, max_x, transform.dx),
                ys: lines(min_y, max_y, transform.dy),
            }
        })
        .collect()
}
