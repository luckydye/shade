use std::path::Path;
use tokio::sync::{Mutex, MutexGuard};

pub struct LibraryDb {
    _db: libsql::Database,
    conn: Mutex<libsql::Connection>,
}

impl LibraryDb {
    pub async fn conn(&self) -> MutexGuard<'_, libsql::Connection> {
        self.conn.lock().await
    }
}

pub async fn init_library_db(path: &Path) -> Result<LibraryDb, String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid library db path: {}", path.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let db = libsql::Builder::new_local(path)
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let conn = db.connect().map_err(|e| e.to_string())?;
    conn.query("PRAGMA journal_mode = WAL", ())
        .await
        .map_err(|e| e.to_string())?;
    conn.query("PRAGMA busy_timeout = 5000", ())
        .await
        .map_err(|e| e.to_string())?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS images (
            fingerprint TEXT PRIMARY KEY NOT NULL,
            source_name TEXT,
            created_at INTEGER NOT NULL
        )",
        (),
    )
    .await
    .map_err(|e| e.to_string())?;
    rename_file_hash_column(&conn, "images").await?;
    rename_file_hash_column(&conn, "edit_versions").await?;
    rename_file_hash_column(&conn, "media_ratings").await?;
    rename_file_hash_column(&conn, "media_tags").await?;
    rename_file_hash_column(&conn, "collection_items").await?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_images_source_name ON images(source_name)",
        (),
    )
    .await
    .map_err(|e| e.to_string())?;
    // Migrate from old integer-version schema to UUID-based schema if needed.
    let needs_migration = {
        let mut rows = conn
            .query(
                "SELECT COUNT(*) FROM pragma_table_info('edit_versions') WHERE name = 'version'",
                (),
            )
            .await
            .map_err(|e| e.to_string())?;
        let row = rows.next().await.map_err(|e| e.to_string())?;
        row.map(|r| r.get::<i64>(0).unwrap_or(0) > 0)
            .unwrap_or(false)
    };
    if needs_migration {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE edit_versions RENAME TO edit_versions_old;
             CREATE TABLE edit_versions (
                 id TEXT PRIMARY KEY NOT NULL,
                 fingerprint TEXT NOT NULL,
                 created_at INTEGER NOT NULL,
                 layers_json TEXT NOT NULL,
                 peer_origin TEXT,
                 FOREIGN KEY (fingerprint) REFERENCES images(fingerprint)
             );
             INSERT INTO edit_versions (id, fingerprint, created_at, layers_json, peer_origin)
                 SELECT lower(hex(randomblob(16))), fingerprint, created_at, layers_json, NULL
                 FROM edit_versions_old;
             DROP TABLE edit_versions_old;
             COMMIT;",
        )
        .await
        .map_err(|e| e.to_string())?;
    } else {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS edit_versions (
                id TEXT PRIMARY KEY NOT NULL,
                fingerprint TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                layers_json TEXT NOT NULL,
                peer_origin TEXT,
                FOREIGN KEY (fingerprint) REFERENCES images(fingerprint)
            )",
            (),
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    conn.execute(
        "CREATE TABLE IF NOT EXISTS media_ratings (
            fingerprint TEXT PRIMARY KEY NOT NULL,
            rating INTEGER NOT NULL CHECK(rating BETWEEN 1 AND 5),
            updated_at INTEGER NOT NULL
        )",
        (),
    )
    .await
    .map_err(|e| e.to_string())?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS media_tags (
            fingerprint TEXT NOT NULL,
            tag TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (fingerprint, tag)
        )",
        (),
    )
    .await
    .map_err(|e| e.to_string())?;
    if table_has_column(&conn, "media_ratings", "media_id").await? {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE media_ratings RENAME TO media_ratings_old;
             CREATE TABLE media_ratings (
                 fingerprint TEXT PRIMARY KEY NOT NULL,
                 rating INTEGER NOT NULL CHECK(rating BETWEEN 1 AND 5),
                 updated_at INTEGER NOT NULL
             );
             INSERT INTO media_ratings (fingerprint, rating, updated_at)
                 SELECT images.fingerprint, old.rating, old.updated_at
                 FROM media_ratings_old old
                 JOIN images ON images.source_name = old.media_id;
             DROP TABLE media_ratings_old;
             COMMIT;",
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    if table_has_column(&conn, "media_tags", "media_id").await? {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE media_tags RENAME TO media_tags_old;
             CREATE TABLE media_tags (
                 fingerprint TEXT NOT NULL,
                 tag TEXT NOT NULL,
                 updated_at INTEGER NOT NULL,
                 PRIMARY KEY (fingerprint, tag)
             );
             INSERT INTO media_tags (fingerprint, tag, updated_at)
                 SELECT images.fingerprint, old.tag, old.updated_at
                 FROM media_tags_old old
                 JOIN images ON images.source_name = old.media_id;
             DROP TABLE media_tags_old;
             COMMIT;",
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    create_edit_sync_tables(&conn).await?;
    crate::edit_assets::create_edit_assets_table(&conn).await?;
    create_metadata_sync_tables(&conn).await?;
    crate::collections::create_collections_tables(&conn).await?;
    Ok(LibraryDb {
        _db: db,
        conn: Mutex::new(conn),
    })
}

/// Peer edit sync bookkeeping. Every write to `edit_versions` or
/// `edit_version_tombstones` stamps the row with the next value of a local
/// monotonic clock (`changed_seq`), so peers can pull "everything changed after
/// N". Triggers do the stamping, so no write path can forget it.
async fn create_edit_sync_tables(conn: &libsql::Connection) -> Result<(), String> {
    if !table_has_column(conn, "edit_versions", "changed_seq").await? {
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE edit_versions ADD COLUMN changed_seq INTEGER NOT NULL DEFAULT 0;
             UPDATE edit_versions SET changed_seq = rowid;
             COMMIT;",
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS edit_sync_clock (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             seq INTEGER NOT NULL
         );
         INSERT OR IGNORE INTO edit_sync_clock (id, seq)
             VALUES (1, (SELECT COALESCE(MAX(changed_seq), 0) FROM edit_versions));
         CREATE TABLE IF NOT EXISTS edit_version_tombstones (
             id TEXT PRIMARY KEY NOT NULL,
             fingerprint TEXT NOT NULL,
             deleted_at INTEGER NOT NULL,
             changed_seq INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_edit_versions_changed_seq
             ON edit_versions(changed_seq);
         CREATE INDEX IF NOT EXISTS idx_edit_version_tombstones_changed_seq
             ON edit_version_tombstones(changed_seq);
         CREATE TRIGGER IF NOT EXISTS edit_versions_stamp_insert
         AFTER INSERT ON edit_versions BEGIN
             UPDATE edit_sync_clock SET seq = seq + 1;
             UPDATE edit_versions SET changed_seq = (SELECT seq FROM edit_sync_clock)
                 WHERE id = NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS edit_versions_stamp_update
         AFTER UPDATE OF layers_json, created_at ON edit_versions BEGIN
             UPDATE edit_sync_clock SET seq = seq + 1;
             UPDATE edit_versions SET changed_seq = (SELECT seq FROM edit_sync_clock)
                 WHERE id = NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS edit_version_tombstones_stamp_insert
         AFTER INSERT ON edit_version_tombstones BEGIN
             UPDATE edit_sync_clock SET seq = seq + 1;
             UPDATE edit_version_tombstones
                 SET changed_seq = (SELECT seq FROM edit_sync_clock) WHERE id = NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS edit_version_tombstones_stamp_update
         AFTER UPDATE OF deleted_at ON edit_version_tombstones BEGIN
             UPDATE edit_sync_clock SET seq = seq + 1;
             UPDATE edit_version_tombstones
                 SET changed_seq = (SELECT seq FROM edit_sync_clock) WHERE id = NEW.id;
         END;",
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Peer metadata sync bookkeeping: one row per fingerprint recording when its
/// rating and its tag set were last changed (including removals) and the
/// `edit_sync_clock` value of that change. Maintained by triggers on
/// `media_ratings` and `media_tags`.
async fn create_metadata_sync_tables(conn: &libsql::Connection) -> Result<(), String> {
    let mut rows = conn
        .query(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'media_metadata_sync'",
            (),
        )
        .await
        .map_err(|e| e.to_string())?;
    let exists = rows.next().await.map_err(|e| e.to_string())?.is_some();
    drop(rows);
    if !exists {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE media_metadata_sync (
                 fingerprint TEXT PRIMARY KEY NOT NULL,
                 rating_updated_at INTEGER,
                 tags_updated_at INTEGER,
                 changed_seq INTEGER NOT NULL DEFAULT 0
             );
             INSERT INTO media_metadata_sync (fingerprint, rating_updated_at, tags_updated_at)
                 SELECT fingerprint, MAX(rating_at), MAX(tags_at) FROM (
                     SELECT fingerprint, updated_at AS rating_at, NULL AS tags_at
                         FROM media_ratings
                     UNION ALL
                     SELECT fingerprint, NULL, MAX(updated_at) FROM media_tags
                         GROUP BY fingerprint
                 ) GROUP BY fingerprint;
             UPDATE media_metadata_sync
                 SET changed_seq = (SELECT seq FROM edit_sync_clock) + rowid;
             UPDATE edit_sync_clock
                 SET seq = seq + (SELECT COALESCE(MAX(rowid), 0) FROM media_metadata_sync);
             COMMIT;",
        )
        .await
        .map_err(|e| e.to_string())?;
    }
    let stamp = |column: &str, value: &str, fingerprint: &str| {
        format!(
            "UPDATE edit_sync_clock SET seq = seq + 1;
             INSERT INTO media_metadata_sync (fingerprint, {column}, changed_seq)
                 VALUES ({fingerprint}, {value}, (SELECT seq FROM edit_sync_clock))
                 ON CONFLICT(fingerprint) DO UPDATE SET
                     {column} = excluded.{column},
                     changed_seq = excluded.changed_seq;"
        )
    };
    let now_ms = "CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)";
    let rating_set = stamp("rating_updated_at", "NEW.updated_at", "NEW.fingerprint");
    let rating_removed = stamp("rating_updated_at", now_ms, "OLD.fingerprint");
    let tag_added = stamp("tags_updated_at", "NEW.updated_at", "NEW.fingerprint");
    let tag_removed = stamp("tags_updated_at", now_ms, "OLD.fingerprint");
    conn.execute_batch(&format!(
        "CREATE INDEX IF NOT EXISTS idx_media_metadata_sync_changed_seq
             ON media_metadata_sync(changed_seq);
         CREATE TRIGGER IF NOT EXISTS media_ratings_stamp_insert
         AFTER INSERT ON media_ratings BEGIN {rating_set} END;
         CREATE TRIGGER IF NOT EXISTS media_ratings_stamp_update
         AFTER UPDATE OF rating, updated_at ON media_ratings BEGIN {rating_set} END;
         CREATE TRIGGER IF NOT EXISTS media_ratings_stamp_delete
         AFTER DELETE ON media_ratings BEGIN {rating_removed} END;
         CREATE TRIGGER IF NOT EXISTS media_tags_stamp_insert
         AFTER INSERT ON media_tags BEGIN {tag_added} END;
         CREATE TRIGGER IF NOT EXISTS media_tags_stamp_delete
         AFTER DELETE ON media_tags BEGIN {tag_removed} END;"
    ))
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// One-shot rename of a legacy `file_hash` column to `fingerprint` on an
/// existing table. Idempotent: does nothing if the table doesn't exist
/// or already uses the new name.
async fn rename_file_hash_column(
    conn: &libsql::Connection,
    table: &str,
) -> Result<(), String> {
    if !table_has_column(conn, table, "file_hash").await? {
        return Ok(());
    }
    let stmt = format!("ALTER TABLE {table} RENAME COLUMN file_hash TO fingerprint");
    conn.execute(stmt.as_str(), ())
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn table_has_column(
    conn: &libsql::Connection,
    table: &str,
    column: &str,
) -> Result<bool, String> {
    let query =
        format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = ?1");
    let mut rows = conn
        .query(query.as_str(), libsql::params![column])
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows
        .next()
        .await
        .map_err(|e| e.to_string())?
        .and_then(|row| row.get::<i64>(0).ok())
        .unwrap_or(0)
        > 0)
}
