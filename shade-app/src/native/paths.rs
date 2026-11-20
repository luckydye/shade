use std::path::{Path, PathBuf};

/// Filesystem locations of the application. Passed in by the host.
#[derive(Clone, Debug)]
pub struct AppPaths {
    /// Config + database directory (`~/.config/shade` on desktop).
    pub config_dir: PathBuf,
    /// Root of the built-in `pictures` library.
    pub pictures_dir: PathBuf,
}

/// Root of the optional model files (gitignored). `SHADE_MODELS_DIR`
/// overrides the workspace `models/` directory for packaged builds.
pub fn models_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("SHADE_MODELS_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("failed to resolve workspace root")?;
    Ok(root.join("models"))
}

pub fn home_dir() -> Result<PathBuf, String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .map_err(|_| "Could not determine home directory".to_string())
}

pub fn filesystem_safe_segment(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .collect()
}

impl AppPaths {
    /// The standard desktop layout under the user's home directory.
    pub fn desktop() -> Result<Self, String> {
        let home = home_dir()?;
        Ok(Self {
            config_dir: home.join(".config/shade"),
            pictures_dir: home.join("Pictures"),
        })
    }
    /// The iOS app-container layout: `$HOME` is the sandbox root, where only
    /// `Library/` and `Documents/` are writable. `Documents/` is the pictures
    /// library so the Files app can put images into it.
    pub fn ios() -> Result<Self, String> {
        let home = home_dir()?;
        Ok(Self {
            config_dir: home.join("Library/Application Support/shade"),
            pictures_dir: home.join("Documents"),
        })
    }
    /// The Android app layout: settings in the app's private storage
    /// (`internal`); the pictures library is `DCIM/` in shared storage, where
    /// the camera saves. Not all of shared storage: the library is watched
    /// recursively, and `Android/data` below it refuses watches.
    pub fn android(internal: &Path, shared_storage: &Path) -> Self {
        Self {
            config_dir: internal.join("shade"),
            pictures_dir: shared_storage.join("DCIM"),
        }
    }
    pub fn presets_dir(&self) -> PathBuf {
        self.config_dir.join("presets")
    }
    pub fn preset_file_path(&self, name: &str) -> Result<PathBuf, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("preset name cannot be empty".into());
        }
        if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
            return Err("preset name contains invalid path characters".into());
        }
        Ok(self.presets_dir().join(format!("{trimmed}.json")))
    }
    pub fn library_db_path(&self) -> PathBuf {
        self.config_dir.join("library.db")
    }
    pub fn library_index_db_path(&self) -> PathBuf {
        shade_io::library_index_db_path(&self.config_dir)
    }
    pub fn thumbnail_cache_db_path(&self) -> PathBuf {
        self.config_dir.join("thumbnails.db")
    }
    /// Local mirror directory of a synced library; created on demand.
    pub fn library_sync_dir(&self, library_id: &str) -> Result<PathBuf, String> {
        let dir = self
            .config_dir
            .join("sync")
            .join(filesystem_safe_segment(library_id));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }
}
