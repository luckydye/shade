//! Ratings, tags and collections: thin wrappers over shade-io that notify
//! the host. Reads go straight to `shade_io` with [`App::library_db_conn`].

use crate::native::app::App;
use crate::native::events::AppEvent;
use shade_io::media_metadata;

pub fn require_fingerprint(fingerprint: &str) -> Result<(), String> {
    if fingerprint.trim().is_empty() {
        return Err("file hash cannot be empty".to_string());
    }
    Ok(())
}

impl App {
    pub async fn set_media_rating(
        &self,
        fingerprint: String,
        rating: Option<u8>,
    ) -> Result<(), String> {
        require_fingerprint(&fingerprint)?;
        media_metadata::persist_media_rating(
            &*self.library_db_conn().await,
            &fingerprint,
            rating,
        )
        .await?;
        self.emit(AppEvent::MediaMetadataChanged {
            fingerprints: vec![fingerprint],
        });
        Ok(())
    }
    pub async fn set_media_tags(
        &self,
        fingerprint: String,
        tags: Vec<String>,
    ) -> Result<(), String> {
        require_fingerprint(&fingerprint)?;
        media_metadata::persist_media_tags(
            &*self.library_db_conn().await,
            &fingerprint,
            &tags,
        )
        .await?;
        self.emit(AppEvent::MediaMetadataChanged {
            fingerprints: vec![fingerprint],
        });
        Ok(())
    }
    /// Import the XMP sidecar rating of a local file without overwriting a
    /// rating the user set. Best-effort: thumbnails must not fail on it.
    pub async fn import_xmp_rating(&self, picture_id: &str, fingerprint: &str) {
        if picture_id.contains("://") {
            return; // skip non-local paths (ccapi://, s3://, etc.)
        }
        let Ok(Some(rating)) =
            shade_io::rating_for_image_path(std::path::Path::new(picture_id))
        else {
            return;
        };
        if let Ok(conn) = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            self.library_db_conn(),
        )
        .await
        {
            let _ =
                media_metadata::insert_media_rating_if_absent(&conn, fingerprint, rating)
                    .await;
        }
    }
    pub async fn create_collection(
        &self,
        library_id: &str,
        name: &str,
    ) -> Result<shade_io::Collection, String> {
        let collection =
            shade_io::create_collection(&*self.library_db_conn().await, library_id, name)
                .await?;
        self.emit(AppEvent::CollectionCreated {
            collection: collection.clone(),
        });
        self.emit(AppEvent::CollectionListChanged);
        Ok(collection)
    }
    pub async fn rename_collection(
        &self,
        collection_id: String,
        name: &str,
    ) -> Result<(), String> {
        shade_io::rename_collection(&*self.library_db_conn().await, &collection_id, name)
            .await?;
        self.emit(AppEvent::CollectionChanged { collection_id });
        Ok(())
    }
    pub async fn delete_collection(&self, collection_id: &str) -> Result<(), String> {
        shade_io::delete_collection(&*self.library_db_conn().await, collection_id)
            .await?;
        self.emit(AppEvent::CollectionListChanged);
        Ok(())
    }
    pub async fn reorder_collection(
        &self,
        collection_id: &str,
        new_position: i64,
    ) -> Result<(), String> {
        shade_io::reorder_collection(
            &*self.library_db_conn().await,
            collection_id,
            new_position,
        )
        .await?;
        self.emit(AppEvent::CollectionListChanged);
        Ok(())
    }
    pub async fn add_to_collection(
        &self,
        collection_id: String,
        fingerprints: Vec<String>,
    ) -> Result<(), String> {
        shade_io::add_collection_items(
            &*self.library_db_conn().await,
            &collection_id,
            fingerprints,
        )
        .await?;
        self.emit(AppEvent::CollectionChanged { collection_id });
        Ok(())
    }
    pub async fn remove_from_collection(
        &self,
        collection_id: String,
        fingerprints: Vec<String>,
    ) -> Result<(), String> {
        shade_io::remove_collection_items(
            &*self.library_db_conn().await,
            &collection_id,
            fingerprints,
        )
        .await?;
        self.emit(AppEvent::CollectionChanged { collection_id });
        Ok(())
    }
}
