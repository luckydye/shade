//! Errors returned by shade-lib.

use crate::{FontId, TextureId};
use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// No GPU adapter is available.
    NoAdapter,
    /// The GPU adapter refused to create a device.
    RequestDevice(wgpu::RequestDeviceError),
    /// Reading rendered pixels back from the GPU failed.
    Readback(wgpu::BufferAsyncError),
    /// An image layer's source was not uploaded with
    /// [`crate::Renderer::set_preview_source`].
    MissingSource(TextureId),
    /// This GPU backend cannot stamp brush masks.
    BrushUnavailable,
    /// A text layer references a font that is not registered on the stack.
    MissingFont(FontId),
    /// Font bytes could not be parsed, or text could not be shaped with them.
    Font(String),
    /// Mask pixels do not match the expected format or size.
    InvalidMask(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoAdapter => write!(f, "no suitable GPU adapter found"),
            Error::RequestDevice(e) => write!(f, "GPU device request failed: {e}"),
            Error::Readback(e) => write!(f, "GPU readback failed: {e}"),
            Error::MissingSource(id) => write!(f, "image source {id} was not uploaded"),
            Error::BrushUnavailable => {
                write!(f, "brush stamping is unavailable on this GPU backend")
            }
            Error::MissingFont(id) => write!(f, "font {id} is not registered"),
            Error::Font(reason) => write!(f, "font error: {reason}"),
            Error::InvalidMask(reason) => write!(f, "invalid mask: {reason}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::RequestDevice(e) => Some(e),
            Error::Readback(e) => Some(e),
            _ => None,
        }
    }
}
