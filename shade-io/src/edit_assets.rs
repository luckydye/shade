//! Content-addressed binary data of edits: added image layers, brush and
//! subject masks, uploaded fonts. Edit versions stay JSON and refer to these
//! rows by [`asset_hash`], so a blob is stored once however many snapshots
//! use it, and autosaving an edit never rewrites it.

use std::collections::HashMap;

/// Hex blake3 digest of `bytes`: the key of an edit asset.
pub fn asset_hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// One stored asset.
#[derive(Clone, Debug)]
pub struct EditAsset {
    pub bytes: Vec<u8>,
    /// Original file name for image layers (a decode hint for camera raw
    /// files); `None` for masks and fonts.
    pub name: Option<String>,
}

pub async fn create_edit_assets_table(conn: &libsql::Connection) -> Result<(), String> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS edit_assets (
            hash TEXT PRIMARY KEY NOT NULL,
            bytes BLOB NOT NULL,
            name TEXT,
            created_at INTEGER NOT NULL
        )",
        (),
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Store `bytes` under `hash` unless already stored. `hash` must be
/// [`asset_hash`] of `bytes`.
pub async fn put_edit_asset(
    conn: &libsql::Connection,
    hash: &str,
    bytes: &[u8],
    name: Option<&str>,
) -> Result<(), String> {
    debug_assert_eq!(asset_hash(bytes), hash, "edit asset stored under a wrong hash");
    let now = crate::media_metadata::unix_timestamp_millis()?;
    conn.execute(
        "INSERT OR IGNORE INTO edit_assets (hash, bytes, name, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        libsql::params![hash, bytes.to_vec(), name, now],
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The stored assets among `hashes`; missing ones are absent from the map.
pub async fn get_edit_assets(
    conn: &libsql::Connection,
    hashes: impl IntoIterator<Item = &str>,
) -> Result<HashMap<String, EditAsset>, String> {
    let mut assets = HashMap::new();
    for hash in hashes {
        if assets.contains_key(hash) {
            continue;
        }
        let mut rows = conn
            .query(
                "SELECT bytes, name FROM edit_assets WHERE hash = ?1",
                [hash],
            )
            .await
            .map_err(|e| e.to_string())?;
        if let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
            assets.insert(
                hash.to_owned(),
                EditAsset {
                    bytes: row.get::<Vec<u8>>(0).map_err(|e| e.to_string())?,
                    name: row.get::<Option<String>>(1).map_err(|e| e.to_string())?,
                },
            );
        }
    }
    Ok(assets)
}

/// Whether `hash` is stored.
pub async fn has_edit_asset(conn: &libsql::Connection, hash: &str) -> Result<bool, String> {
    let mut rows = conn
        .query("SELECT 1 FROM edit_assets WHERE hash = ?1", [hash])
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows.next().await.map_err(|e| e.to_string())?.is_some())
}
