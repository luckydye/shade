//! Errors returned by shade-lib.

use crate::{FontId, TextureId};
use std::fmt;

/// Why a shade-lib operation failed.
#[derive(Debug)]
pub enum Error {
    /// No GPU adapter is available.
    NoAdapter(wgpu::RequestAdapterError),
    /// The GPU adapter refused to create a device.
    RequestDevice(wgpu::RequestDeviceError),
    /// Reading rendered pixels back from the GPU failed.
    Readback(wgpu::BufferAsyncError),
    /// Waiting for the GPU to finish failed (e.g. the device was lost).
    Poll(wgpu::PollError),
    /// A visible image layer's texture id is not among the sources passed to
    /// [`crate::Renderer::render`].
    MissingSource(TextureId),
    /// A text layer references a font that is not registered on the stack.
    MissingFont(FontId),
    /// Font bytes could not be parsed, or text could not be shaped with them.
    Font(String),
    /// Mask pixels do not match the expected format or size.
    InvalidMask(String),
}

/// Result of a shade-lib operation.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoAdapter(e) => write!(f, "no suitable GPU adapter found: {e}"),
            Error::RequestDevice(e) => write!(f, "GPU device request failed: {e}"),
            Error::Readback(e) => write!(f, "GPU readback failed: {e}"),
            Error::Poll(e) => write!(f, "waiting for the GPU failed: {e}"),
            Error::MissingSource(id) => write!(f, "image source {id} is missing"),
            Error::MissingFont(id) => write!(f, "font {id} is not registered"),
            Error::Font(reason) => write!(f, "font error: {reason}"),
            Error::InvalidMask(reason) => write!(f, "invalid mask: {reason}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::NoAdapter(e) => Some(e),
            Error::RequestDevice(e) => Some(e),
            Error::Readback(e) => Some(e),
            Error::Poll(e) => Some(e),
            _ => None,
        }
    }
}
