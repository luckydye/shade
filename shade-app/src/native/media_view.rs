//! Native data for the media view (port of `use-library-items.ts`,
//! `use-collections.ts` and the library predicates of `media-utils.ts`).

use std::collections::HashSet;

use crate::media::{local_media_key, peer_media_key, MediaItem, PeerPicture};
use crate::native::app::App;
use crate::native::media_libraries::MediaLibrary;

impl MediaLibrary {
    pub fn is_peer(&self) -> bool {
        self.kind == "peer"
    }

    pub fn is_camera(&self) -> bool {
        self.kind == "camera"
    }

    pub fn is_s3(&self) -> bool {
        self.kind == "s3"
    }

    /// The built-in pictures library stays first and cannot be reordered.
    pub fn is_pinned(&self) -> bool {
        self.id == "pictures"
    }

    pub fn is_offline(&self) -> bool {
        self.is_online == Some(false)
    }

    pub fn is_refreshing(&self) -> bool {
        self.kind == "directory" && self.is_refreshing == Some(true)
    }

    pub fn is_writable(&self) -> bool {
        !self.is_peer() && !self.readonly && !self.is_offline()
    }

    pub fn can_refresh(&self) -> bool {
        self.is_s3() || (!self.is_peer() && !self.is_camera() && !self.is_offline())
    }

    pub fn peer_id(&self) -> Option<&str> {
        self.id.strip_prefix("peer:")
    }
}

pub struct MediaListing {
    pub items: Vec<MediaItem>,
    /// False while a first scan of the library is still running.
    pub is_complete: bool,
}

/// Seconds the local time zone is ahead of UTC (for month grouping).
pub fn local_utc_offset_seconds() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

impl App {
    /// Items of any library kind, with stored ratings applied.
    pub async fn list_media_items(&self, library_id: &str) -> Result<MediaListing, String> {
        let mut listing = match library_id.strip_prefix("peer:") {
            Some(peer_id) => MediaListing {
                items: self
                    .list_peer_pictures(peer_id)
                    .await?
                    .into_iter()
                    .map(|picture| MediaItem {
                        key: peer_media_key(peer_id, &picture.id),
                        path: shade_io::peer_media_path(peer_id, &picture.id),
                        peer: Some(PeerPicture {
                            peer_id: peer_id.to_owned(),
                            id: picture.id,
                        }),
                        name: picture.name,
                        fingerprint: None,
                        modified_at: picture.modified_at,
                        has_snapshots: picture.has_snapshots,
                        latest_snapshot_id: picture.latest_snapshot_id,
                        rating: None,
                        tags: Vec::new(),
                    })
                    .collect(),
                is_complete: true,
            },
            None => {
                let listing = self.list_library_images(library_id).await?;
                MediaListing {
                    items: listing
                        .items
                        .into_iter()
                        .map(|image| MediaItem {
                            key: local_media_key(&image.path),
                            name: image.name,
                            path: image.path,
                            peer: None,
                            fingerprint: image.fingerprint,
                            modified_at: image.modified_at,
                            has_snapshots: image.metadata.has_snapshots,
                            latest_snapshot_id: image.metadata.latest_snapshot_id,
                            rating: image.metadata.rating,
                            tags: image.metadata.tags,
                        })
                        .collect(),
                    is_complete: listing.is_complete,
                }
            }
        };
        let rating_id = |item: &MediaItem| match &item.peer {
            Some(_) => item.key.clone(),
            None => item.collection_fingerprint().expect("local item").to_owned(),
        };
        let ids: Vec<String> = listing.items.iter().map(rating_id).collect();
        let ratings =
            shade_io::media_metadata::load_media_ratings_map(&*self.library_db_conn().await, &ids)
                .await?;
        for (item, id) in listing.items.iter_mut().zip(&ids) {
            if let Some(rating) = ratings.get(id) {
                item.rating = Some(*rating);
            }
        }
        Ok(listing)
    }

    pub async fn list_collections(
        &self,
        library_id: &str,
    ) -> Result<Vec<shade_io::Collection>, String> {
        shade_io::list_collections(&*self.library_db_conn().await, library_id).await
    }

    /// Fingerprints of the members of a collection.
    pub async fn collection_fingerprints(
        &self,
        collection_id: &str,
    ) -> Result<HashSet<String>, String> {
        Ok(
            shade_io::list_collection_items(&*self.library_db_conn().await, collection_id)
                .await?
                .into_iter()
                .map(|item| item.fingerprint)
                .collect(),
        )
    }
}
