use crate::{
    library_config_id, peer_library_id, s3_library_id, LibraryConfig, LibraryMode,
    LocalLibraryConfig, PeerLibraryConfig, S3LibraryConfig,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct AppConfig {
    pub libraries: Vec<LibraryConfig>,
    pub library_order: Vec<String>,
    pub library_modes: HashMap<String, LibraryMode>,
    pub sync_targets: HashMap<String, String>,
    pub p2p_secret_key: Option<[u8; 32]>,
}

const PINNED_LIBRARY_ID: &str = "pictures";

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
struct PersistedAppConfig {
    libraries: Vec<LibraryConfig>,
    library_order: Vec<String>,
    library_modes: HashMap<String, LibraryMode>,
    sync_targets: HashMap<String, String>,
    directories: Vec<String>,
    s3_libraries: Vec<S3LibraryConfig>,
    paired_peers: Vec<String>,
    p2p_secret_key: Option<[u8; 32]>,
}

pub fn app_config_path(config_dir: &Path) -> PathBuf {
    config_dir.join("config.json")
}

pub fn load_app_config(config_dir: &Path) -> Result<AppConfig, String> {
    let path = app_config_path(config_dir);
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    serde_json::from_str::<PersistedAppConfig>(&json)
        .map(migrate_app_config)
        .map_err(|error| format!("invalid app config at {}: {error}", path.display()))
}

pub fn save_app_config(config_dir: &Path, config: &AppConfig) -> Result<(), String> {
    let path = app_config_path(config_dir);
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid config path: {}", path.display()))?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let json = serde_json::to_string_pretty(config).map_err(|error| error.to_string())?;
    std::fs::write(&path, json).map_err(|error| error.to_string())
}

pub fn is_peer_paired(config: &AppConfig, peer_endpoint_id: &str) -> bool {
    config.libraries.iter().any(|library| {
        matches!(
            library,
            LibraryConfig::Peer(config) if config.peer_id == peer_endpoint_id
        )
    })
}

pub fn pair_peer(
    config: &mut AppConfig,
    peer_endpoint_id: &str,
    peer_name: Option<&str>,
) -> bool {
    let normalized_peer_name = peer_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned);
    for library in &mut config.libraries {
        let LibraryConfig::Peer(existing) = library else {
            continue;
        };
        if existing.peer_id != peer_endpoint_id {
            continue;
        }
        if normalized_peer_name.is_none() || existing.name == normalized_peer_name {
            return false;
        }
        existing.name = normalized_peer_name;
        return true;
    }
    upsert_library_config(
        &mut config.libraries,
        LibraryConfig::Peer(PeerLibraryConfig {
            peer_id: peer_endpoint_id.to_owned(),
            name: normalized_peer_name,
        }),
    );
    append_library_order_id(&mut config.library_order, peer_library_id(peer_endpoint_id));
    true
}

pub fn upsert_library_config(libraries: &mut Vec<LibraryConfig>, library: LibraryConfig) {
    let id = library_config_id(&library);
    match libraries
        .iter()
        .position(|existing| library_config_id(existing) == id)
    {
        Some(index) => libraries[index] = library,
        None => libraries.push(library),
    }
}

pub fn append_library_order_id(library_order: &mut Vec<String>, library_id: String) {
    if !library_order
        .iter()
        .any(|candidate| candidate == &library_id)
    {
        library_order.push(library_id);
    }
}

pub fn remove_library_order_id(library_order: &mut Vec<String>, library_id: &str) {
    library_order.retain(|candidate| candidate != library_id);
}

pub fn normalize_library_order(
    library_order: &mut Vec<String>,
    libraries: &[LibraryConfig],
) {
    library_order.retain(|library_id| library_id != PINNED_LIBRARY_ID);
    library_order.retain(|library_id| {
        libraries
            .iter()
            .any(|library| library_config_id(library) == *library_id)
    });
    library_order.insert(0, PINNED_LIBRARY_ID.to_string());
    for library in libraries {
        let library_id = library_config_id(library);
        if library_id == PINNED_LIBRARY_ID {
            continue;
        }
        append_library_order_id(library_order, library_id);
    }
}

fn migrate_app_config(config: PersistedAppConfig) -> AppConfig {
    let mut libraries = config.libraries;
    for directory in config.directories {
        upsert_library_config(
            &mut libraries,
            LibraryConfig::Local(LocalLibraryConfig { path: directory }),
        );
    }
    for s3_library in config.s3_libraries {
        upsert_library_config(&mut libraries, LibraryConfig::S3(s3_library));
    }
    for peer_id in config.paired_peers {
        upsert_library_config(
            &mut libraries,
            LibraryConfig::Peer(PeerLibraryConfig {
                peer_id,
                name: None,
            }),
        );
    }
    let s3_id_migrations = libraries
        .iter()
        .filter_map(|library| {
            let LibraryConfig::S3(config) = library else {
                return None;
            };
            let old_id = format!("s3:{}", config.id);
            let new_id = s3_library_id(&config.id);
            (old_id != new_id).then_some((old_id, new_id))
        })
        .collect::<Vec<_>>();
    let mut library_order = if config.library_order.is_empty() {
        libraries.iter().map(library_config_id).collect::<Vec<_>>()
    } else {
        migrate_library_ids(config.library_order, &s3_id_migrations)
    };
    normalize_library_order(&mut library_order, &libraries);
    if library_order.first().map(String::as_str) != Some(PINNED_LIBRARY_ID) {
        library_order.insert(0, PINNED_LIBRARY_ID.to_string());
    }
    AppConfig {
        libraries,
        library_order,
        library_modes: migrate_library_id_map(config.library_modes, &s3_id_migrations),
        sync_targets: migrate_sync_targets(config.sync_targets, &s3_id_migrations),
        p2p_secret_key: config.p2p_secret_key,
    }
}

fn migrate_library_id(id: String, migrations: &[(String, String)]) -> String {
    migrations
        .iter()
        .find_map(|(old_id, new_id)| (id == *old_id).then(|| new_id.clone()))
        .unwrap_or(id)
}

fn migrate_library_ids(ids: Vec<String>, migrations: &[(String, String)]) -> Vec<String> {
    ids.into_iter()
        .map(|id| migrate_library_id(id, migrations))
        .collect()
}

fn migrate_library_id_map<T>(
    values: HashMap<String, T>,
    migrations: &[(String, String)],
) -> HashMap<String, T> {
    values
        .into_iter()
        .map(|(key, value)| (migrate_library_id(key, migrations), value))
        .collect()
}

fn migrate_sync_targets(
    values: HashMap<String, String>,
    migrations: &[(String, String)],
) -> HashMap<String, String> {
    values
        .into_iter()
        .map(|(key, value)| {
            (
                migrate_library_id(key, migrations),
                migrate_library_id(value, migrations),
            )
        })
        .collect()
}

/// Refresh persisted peer library names from currently discovered peers.
/// Returns whether the config changed.
pub fn sync_persisted_peer_names(
    config: &mut AppConfig,
    discovered_peers: &std::collections::HashMap<String, crate::p2p::LocalPeer>,
) -> bool {
    let persisted_peer_names = config
        .libraries
        .iter()
        .filter_map(|library| {
            let LibraryConfig::Peer(peer_config) = library else {
                return None;
            };
            discovered_peers
                .get(&peer_config.peer_id)
                .map(|peer| (peer_config.peer_id.clone(), peer.name.clone()))
        })
        .collect::<Vec<_>>();
    let mut changed = false;
    for (peer_endpoint_id, peer_name) in persisted_peer_names {
        changed |= pair_peer(config, &peer_endpoint_id, Some(peer_name.as_str()));
    }
    changed
}

/// Replace the library order with `library_order`, pinning `pictures` first.
/// Errors on duplicates.
pub fn set_library_order(
    config: &mut AppConfig,
    library_order: Vec<String>,
) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    let mut normalized_order = Vec::with_capacity(library_order.len() + 1);
    normalized_order.push(PINNED_LIBRARY_ID.to_string());
    for library_id in &library_order {
        if library_id == PINNED_LIBRARY_ID {
            continue;
        }
        if !seen.insert(library_id) {
            return Err(format!("duplicate media library in order: {library_id}"));
        }
        normalized_order.push(library_id.clone());
    }
    config.library_order = normalized_order;
    Ok(())
}
