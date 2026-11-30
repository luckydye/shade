use crate::native::app::App;
use crate::native::events::AppEvent;
use crate::native::media_libraries::MediaLibrary;

impl App {
    pub fn load_app_config(&self) -> crate::Result<shade_io::AppConfig> {
        Ok(shade_io::load_app_config(&self.paths.config_dir)?)
    }
    pub fn save_app_config(&self, config: &shade_io::AppConfig) -> crate::Result<()> {
        Ok(shade_io::save_app_config(&self.paths.config_dir, config)?)
    }
    pub fn load_p2p_secret_key(&self) -> crate::Result<Option<iroh::SecretKey>> {
        Ok(self
            .load_app_config()?
            .p2p_secret_key
            .map(|bytes| iroh::SecretKey::from_bytes(&bytes)))
    }
    pub fn save_p2p_secret_key(&self, secret_key: [u8; 32]) -> crate::Result<()> {
        let mut config = self.load_app_config()?;
        config.p2p_secret_key = Some(secret_key);
        self.save_app_config(&config)
    }
    pub fn is_peer_paired(&self, peer_endpoint_id: &str) -> crate::Result<bool> {
        Ok(shade_io::is_peer_paired(
            &self.load_app_config()?,
            peer_endpoint_id,
        ))
    }
    /// Persist the pairing and notify the host.
    pub fn pair_peer(
        &self,
        peer_endpoint_id: &str,
        peer_name: Option<&str>,
    ) -> crate::Result<()> {
        let mut config = self.load_app_config()?;
        if shade_io::pair_peer(&mut config, peer_endpoint_id, peer_name) {
            self.save_app_config(&config)?;
        }
        self.wake_peer_sync();
        self.emit(AppEvent::PeerPaired {
            peer_id: peer_endpoint_id.to_owned(),
            name: String::new(),
        });
        Ok(())
    }
    pub fn set_media_library_order(
        &self,
        library_order: Vec<String>,
    ) -> crate::Result<()> {
        let mut config = self.load_app_config()?;
        shade_io::set_library_order(&mut config, library_order)?;
        self.save_app_config(&config)?;
        self.emit(AppEvent::MediaLibrariesChanged);
        Ok(())
    }
}

/// Sort `libraries` by `order`, keeping `pictures` first and appending
/// libraries missing from `order`.
pub fn ordered_library_entries(
    libraries: Vec<MediaLibrary>,
    order: &[String],
) -> Vec<MediaLibrary> {
    let mut order = order.to_vec();
    if let Some(index) = order.iter().position(|library_id| library_id == "pictures") {
        if index != 0 {
            let pictures = order.remove(index);
            order.insert(0, pictures);
        }
    } else {
        order.insert(0, "pictures".to_string());
    }
    for library in &libraries {
        if !order.iter().any(|candidate| candidate == &library.id) {
            order.push(library.id.clone());
        }
    }
    let mut positions = std::collections::HashMap::new();
    for (index, library_id) in order.iter().enumerate() {
        positions.insert(library_id.clone(), index);
    }
    let mut libraries = libraries;
    libraries.sort_by(|left, right| {
        let left_index = positions
            .get(&left.id)
            .copied()
            .unwrap_or_else(|| panic!("missing library order entry for {}", left.id));
        let right_index = positions
            .get(&right.id)
            .copied()
            .unwrap_or_else(|| panic!("missing library order entry for {}", right.id));
        left_index.cmp(&right_index)
    });
    libraries
}
