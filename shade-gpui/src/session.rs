//! UI state kept between launches in `ui-state.json` next to the app config:
//! the open library, the grid zoom per library and the images on the editor
//! canvas. Written whenever one of them changes; restored on start.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const SESSION_FILE: &str = "ui-state.json";

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
pub struct Session {
    pub active_library: Option<String>,
    /// Library id -> grid zoom level index.
    pub library_zoom: HashMap<String, usize>,
    /// Canvas images in canvas order.
    pub artboards: Vec<SessionArtboard>,
    /// Media locator of the selected canvas image.
    pub selected: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct SessionArtboard {
    /// Media locator the image was opened from.
    pub path: String,
    /// World position of the image's center.
    pub center: (f64, f64),
}

pub fn session_path(config_dir: &Path) -> PathBuf {
    config_dir.join(SESSION_FILE)
}

/// The saved session; empty before the first save.
pub fn load(path: &Path) -> Result<Session, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("invalid UI state in {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(Session::default())
        }
        Err(error) => Err(format!("failed to read {}: {error}", path.display())),
    }
}

pub fn save(path: &Path, session: &Session) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(session).map_err(|error| error.to_string())?;
    std::fs::write(path, json)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))
}
