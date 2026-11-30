//! Errors returned by shade-app.

use shade_lib::document::DocumentError;
use std::fmt;

/// Why a shade-app operation failed.
#[derive(Debug)]
pub enum Error {
    /// The document rejected an edit or a saved document.
    Document(DocumentError),
    /// Rendering, or building render input, failed in shade-lib.
    Render(shade_lib::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    /// A library database operation failed.
    #[cfg(feature = "native")]
    Database(libsql::Error),
    /// Decoding, library or sync work in shade-io failed.
    #[cfg(feature = "native")]
    ShadeIo(anyhow::Error),
    /// A background task panicked or was cancelled.
    #[cfg(feature = "native")]
    Task(tokio::task::JoinError),
    /// Encoding or decoding an image with the `image` crate failed.
    #[cfg(feature = "native")]
    Image(image::ImageError),
    /// The app's own machinery failed: a worker or channel went away, the
    /// clock is before 1970.
    Internal(String),
    /// The work was overtaken by a newer request (another image opened); not
    /// a failure to report.
    Superseded,
    /// A request that cannot be carried out: invalid arguments, no open
    /// image, a missing file or layer, ...
    Invalid(String),
}

/// Result of a shade-app operation.
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Document(e) => write!(f, "{e}"),
            Error::Render(e) => write!(f, "{e}"),
            Error::Io(e) => write!(f, "{e}"),
            Error::Json(e) => write!(f, "invalid JSON: {e}"),
            #[cfg(feature = "native")]
            Error::Database(e) => write!(f, "database error: {e}"),
            #[cfg(feature = "native")]
            Error::ShadeIo(e) => write!(f, "{e:#}"),
            #[cfg(feature = "native")]
            Error::Task(e) => write!(f, "background task failed: {e}"),
            #[cfg(feature = "native")]
            Error::Image(e) => write!(f, "image error: {e}"),
            Error::Internal(message) => write!(f, "internal error: {message}"),
            Error::Superseded => f.write_str("image load superseded by newer request"),
            Error::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Document(e) => Some(e),
            Error::Render(e) => Some(e),
            Error::Io(e) => Some(e),
            Error::Json(e) => Some(e),
            #[cfg(feature = "native")]
            Error::Database(e) => Some(e),
            #[cfg(feature = "native")]
            Error::ShadeIo(e) => Some(e.as_ref()),
            #[cfg(feature = "native")]
            Error::Task(e) => Some(e),
            #[cfg(feature = "native")]
            Error::Image(e) => Some(e),
            Error::Internal(_) => None,
            Error::Superseded => None,
            Error::Invalid(_) => None,
        }
    }
}

macro_rules! from {
    ($($(#[$attr:meta])* $source:ty => $variant:ident,)*) => {$(
        $(#[$attr])*
        impl From<$source> for Error {
            fn from(error: $source) -> Self {
                Error::$variant(error)
            }
        }
    )*};
}

from! {
    DocumentError => Document,
    shade_lib::Error => Render,
    std::io::Error => Io,
    serde_json::Error => Json,
    #[cfg(feature = "native")]
    libsql::Error => Database,
    #[cfg(feature = "native")]
    anyhow::Error => ShadeIo,
    #[cfg(feature = "native")]
    tokio::task::JoinError => Task,
    #[cfg(feature = "native")]
    image::ImageError => Image,
    String => Invalid,
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Error::Invalid(message.to_owned())
    }
}

/// For hosts that show errors as text.
impl From<Error> for String {
    fn from(error: Error) -> Self {
        error.to_string()
    }
}
