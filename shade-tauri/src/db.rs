use crate::paths::{library_db_path, library_index_db_path, thumbnail_cache_db_path};
use std::sync::Arc;

pub(crate) static LIBRARY_DB: tokio::sync::OnceCell<shade_io::LibraryDb> =
    tokio::sync::OnceCell::const_new();
pub(crate) static LIBRARY_INDEX_DB: tokio::sync::OnceCell<Arc<shade_io::LibraryIndexDb>> =
    tokio::sync::OnceCell::const_new();

pub(crate) async fn library_db_conn(
) -> tokio::sync::MutexGuard<'static, libsql::Connection> {
    LIBRARY_DB
        .get()
        .expect("library db not initialized")
        .conn()
        .await
}

pub async fn setup_library_db() -> Result<(), String> {
    let path = library_db_path()?;
    let db = shade_io::init_library_db(&path).await?;
    LIBRARY_DB
        .set(db)
        .map_err(|_| "library db already initialized".to_string())
}

pub async fn setup_library_index_db() -> Result<Arc<shade_io::LibraryIndexDb>, String> {
    let path = library_index_db_path()?;
    let db = Arc::new(shade_io::LibraryIndexDb::open(&path).await?);
    LIBRARY_INDEX_DB
        .set(db.clone())
        .map_err(|_| "library index db already initialized".to_string())?;
    Ok(db)
}

pub(crate) fn library_index_db() -> &'static Arc<shade_io::LibraryIndexDb> {
    LIBRARY_INDEX_DB
        .get()
        .expect("library index db not initialized")
}

pub(crate) const SUPERSEDED_IMAGE_LOAD_ERROR: &str =
    "image load superseded by newer request";

pub async fn open_thumbnail_cache_db() -> Result<shade_io::ThumbnailCacheDb, String> {
    shade_io::ThumbnailCacheDb::open(&thumbnail_cache_db_path()?).await
}
