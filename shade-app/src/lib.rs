//! Tauri-free application core of Shade.
//!
//! * [`editor`] — pure document state and mutations (always available).
//! * [`App`] (feature `native`) — the desktop application core a host
//!   (Tauri shell, GPUI app) owns. Host → core is plain method calls; core →
//!   host is [`AppHost`]: typed [`AppEvent`]s, rendered [`PreviewFrame`]s and
//!   the peer-pairing confirmation.

pub mod editor;
pub mod media;

#[cfg(feature = "native")]
mod native;
#[cfg(feature = "native")]
pub use native::*;
