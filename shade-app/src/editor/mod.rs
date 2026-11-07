//! Pure document core: editor state and every layer-stack mutation. No I/O,
//! no async; hosts (the native [`crate::App`], later shade-wasm) wrap these
//! with persistence and change notification.

pub mod edit_apply;
pub mod history;
pub mod layers;
pub mod masks;
pub mod presets;
pub mod state;
pub mod text_layers;

pub use edit_apply::EditParams;
pub use history::History;
pub use layers::*;
pub use masks::*;
pub use presets::{PresetFile, BUNDLED_PRESETS};
pub use state::*;
pub use text_layers::*;
