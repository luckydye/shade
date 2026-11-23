//! GPUI state and logic shared by the Shade apps (`shade-desktop`, and the
//! touch app to come): the store, the core bridge, the canvas and its pure
//! geometry, media browsing, overlays and theme tokens. Nothing in here lays
//! out a screen; each app owns its views.

pub mod adjustments;
pub mod canvas;
pub mod canvas_math;
pub mod core;
pub mod icons;
pub mod inspector_state;
pub mod layer_tools;
pub mod media;
pub mod overlays;
pub mod presets;
pub mod remote_control;
pub mod s3_inputs;
pub mod session;
pub mod stage;
pub mod status;
pub mod store;
pub mod theme;
pub mod toasts;
pub mod transition;
pub mod widgets;
