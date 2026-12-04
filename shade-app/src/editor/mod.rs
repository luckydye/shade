//! The hosts' editor state: the open [`shade_lib::document::Document`] plus
//! what the hosts track around it, driven through the index-based protocols
//! of the native app and the web worker. No I/O, no async; hosts wrap these
//! with persistence and change notification.

pub mod auto;
pub mod edit_apply;
pub mod layers;
pub mod masks;
pub mod presets;
pub mod state;
pub mod text_layers;

pub use edit_apply::{AdjustmentKind, EditParams};
pub use layers::*;
pub use masks::*;
pub use presets::{bundled_preset_json, BUNDLED_PRESETS};
pub use shade_lib::document::{EditData, Preset};
pub use state::*;
pub use text_layers::*;
