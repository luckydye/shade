//! Pure canvas / viewport geometry shared by the GPUI app and the web build.
//! Ported from `shade-web/src/viewport` and the pure math parts of `shade-web`.

pub mod controls;
pub mod crop;
pub mod curve;
pub mod freehand;
pub mod grid;
pub mod layer_transform;
pub mod scope;
pub mod snap;
pub mod transform;
pub mod types;
pub mod view;

/// JavaScript `Math.round`: rounds half towards +infinity (`-0.5 -> 0`),
/// unlike `f64::round` which rounds half away from zero.
pub fn js_round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}
