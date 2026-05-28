use crate::config::load_app_config;
use crate::db::library_index_db;
use crate::media_libraries::{desktop_local_library_roots, local_library_is_available};
use shade_io::{has_persisted_library_index, has_persisted_library_index_by_root};
use tauri::Manager;

pub fn prime_missing_library_indexes<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<(), String> {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let index_db = library_index_db();
        let library_scan_service = app.state::<crate::LibraryScanService>().0.clone();
        let s3_scan_service = app.state::<crate::S3LibraryScanService>().0.clone();
        for (library_id, root) in desktop_local_library_roots()? {
            if !local_library_is_available(&root) {
                continue;
            }
            library_scan_service.watch_library(&library_id, root.clone())?;
            if tauri::async_runtime::block_on(has_persisted_library_index(
                index_db,
                &library_id,
                &root,
            ))? {
                continue;
            }
            tauri::async_runtime::block_on(
                library_scan_service.refresh_library(&library_id, root),
            )?;
        }
        for library in load_app_config()?.libraries {
            let shade_io::LibraryConfig::S3(config) = library else {
                continue;
            };
            if tauri::async_runtime::block_on(has_persisted_library_index_by_root(
                index_db,
                &shade_io::s3_library_id(&config.id),
                &shade_io::format_s3_library_detail(&config),
            ))? {
                continue;
            }
            tauri::async_runtime::block_on(s3_scan_service.refresh_library(&config))?;
        }
        Ok(())
    }
}
