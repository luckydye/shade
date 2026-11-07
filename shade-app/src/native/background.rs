//! Long-running background services started by [`App::start`].

use crate::native::app::App;
use crate::native::events::AppEvent;
use crate::native::media_libraries::local_library_is_available;
use std::sync::Arc;

impl App {
    /// Rescan local subnets for CCAPI cameras every 10 s, notifying the host
    /// when the set of hosts changes. Stops when the app is dropped.
    pub fn spawn_camera_discovery(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut last_hosts: Vec<String> = Vec::new();
            loop {
                let hosts = shade_io::scan_ccapi_hosts_on_local_subnets()
                    .await
                    .expect("camera discovery scan failed");
                let Some(app) = weak.upgrade() else {
                    return;
                };
                app.camera_discovery.replace_hosts(hosts.clone()).await;
                if hosts != last_hosts {
                    last_hosts = hosts.clone();
                    app.emit(AppEvent::CameraHostsChanged { hosts });
                }
                drop(app);
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
        });
    }

    /// Watch every available local library and build any library index that
    /// has never been persisted (local and S3).
    pub async fn prime_missing_library_indexes(&self) -> Result<(), String> {
        for (library_id, root) in self.local_library_roots()? {
            if !local_library_is_available(&root) {
                continue;
            }
            self.library_scan.watch_library(&library_id, root.clone())?;
            if shade_io::has_persisted_library_index(
                &self.library_index_db,
                &library_id,
                &root,
            )
            .await?
            {
                continue;
            }
            self.library_scan.refresh_library(&library_id, root).await?;
        }
        for library in self.load_app_config()?.libraries {
            let shade_io::LibraryConfig::S3(config) = library else {
                continue;
            };
            if shade_io::has_persisted_library_index_by_root(
                &self.library_index_db,
                &shade_io::s3_library_id(&config.id),
                &shade_io::format_s3_library_detail(&config),
            )
            .await?
            {
                continue;
            }
            self.s3_library_scan.refresh_library(&config).await?;
        }
        Ok(())
    }
}
