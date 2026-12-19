pub mod file_fingerprint;

#[cfg(feature = "native")]
pub mod app_config;
#[cfg(feature = "native")]
pub mod camera_discovery;
#[cfg(feature = "native")]
pub mod camera_services;
#[cfg(feature = "native")]
pub mod ccapi;
#[cfg(feature = "native")]
pub mod collections;
#[cfg(feature = "native")]
pub mod edit_assets;
#[cfg(feature = "native")]
pub(crate) mod file_fingerprint_cache;
#[cfg(feature = "native")]
pub(crate) mod file_fingerprint_io;
#[cfg(feature = "native")]
pub mod image_loader;
#[cfg(feature = "native")]
pub mod library_db;
#[cfg(feature = "native")]
pub mod library_index;
#[cfg(feature = "native")]
pub mod library_scan_service;
#[cfg(feature = "native")]
pub mod library_source;
#[cfg(feature = "native")]
pub mod media_metadata;
#[cfg(feature = "native")]
pub mod p2p;
#[cfg(feature = "native")]
pub mod s3_library_scan_service;
#[cfg(feature = "native")]
pub mod thumbnail_cache;
#[cfg(feature = "native")]
pub mod thumbnail_loader;
#[cfg(feature = "native")]
pub mod thumbnail_queue;
#[cfg(feature = "ffmpeg")]
pub mod video_decoder;
#[cfg(feature = "ffmpeg")]
pub mod video_encoder;

pub use file_fingerprint::{fingerprint_from_bytes, fingerprint_local};
pub use libshade_decode::{
    decode_bytes, decode_file, encode_jpeg, encode_png, load_image, load_image_bytes,
    load_image_bytes_f32_with_info, load_image_bytes_preview, load_image_f32_with_info,
    load_image_preview, save_image, save_jpeg, save_png, SourceImageInfo,
};

#[cfg(feature = "native")]
pub use app_config::{
    append_library_order_id, is_peer_paired, load_app_config, normalize_library_order,
    pair_peer, remove_library_order_id, save_app_config, set_library_order,
    sync_persisted_peer_names, upsert_library_config, AppConfig,
};
#[cfg(feature = "native")]
pub use camera_discovery::{ccapi_host_is_online, scan_ccapi_hosts_on_local_subnets};
#[cfg(feature = "native")]
pub use camera_services::{CameraDiscoveryService, CameraThumbnailService};
#[cfg(feature = "native")]
pub use collections::{
    add_collection_items, create_collection, create_collections_tables,
    delete_collection, list_collection_items, list_collections, remove_collection_items,
    rename_collection, reorder_collection, Collection, CollectionItem,
};
#[cfg(feature = "native")]
pub use image_loader::{
    decode_image_bytes_with_info, load_picture_bytes, open_image, open_local_image,
    OpenedImage,
};
#[cfg(feature = "native")]
pub use library_db::{init_library_db, LibraryDb};
#[cfg(feature = "native")]
pub use library_index::{
    delete_persisted_library_index, delete_persisted_library_index_item,
    has_persisted_library_index, has_persisted_library_index_by_root,
    is_supported_library_image, library_index_db_path,
    load_persisted_library_index_by_root, picture_display_name, rating_for_image_path,
    replace_persisted_library_index_by_root, scan_directory_images,
    sort_indexed_library_items, IndexedLibraryImage, LibraryIndexDb,
};
#[cfg(feature = "native")]
pub use library_scan_service::{
    flush_library_scan_batch, LibraryScanService, LibraryScanSnapshot,
};
#[cfg(feature = "native")]
pub use library_source::{
    camera_library_id, delete_s3_object, display_s3_library_name,
    fetch_url_bytes, format_s3_library_detail, get_s3_object_bytes,
    head_s3_object_modified_at, library_config_id, list_s3_objects, list_s3_objects_page,
    is_s3_library_id, local_library_id, media_path_for_s3_object, normalize_s3_library_input,
    parse_peer_media_path, parse_s3_media_path, peer_library_id, peer_media_path,
    put_s3_object_bytes, put_s3_object_bytes_with_atime,
    resolve_s3_source_id_from_library_id, s3_library_id,
    AddS3LibraryParams, CameraLibraryConfig, LibraryConfig, LibraryMode,
    LocalLibraryConfig, PeerLibraryConfig, S3LibraryConfig,
};
#[cfg(feature = "native")]
pub use s3_library_scan_service::{
    scan_s3_library_into_snapshot, start_s3_library_scan, S3LibraryScanService,
};
#[cfg(feature = "native")]
pub use thumbnail_cache::{thumbnail_cache_key, ThumbnailCacheDb, ThumbnailCacheEntry};
#[cfg(feature = "native")]
pub use thumbnail_loader::{
    generate_desktop_thumbnail, load_thumbnail_bytes, spawn_thumbnail_workers,
    ThumbnailResponseSender,
};
#[cfg(feature = "native")]
pub use thumbnail_queue::ThumbnailQueue;
#[cfg(feature = "ffmpeg")]
pub use video_decoder::{FrameInfo, VideoDecoder};
#[cfg(feature = "ffmpeg")]
pub use video_encoder::{VideoCodec, VideoEncoder};

#[cfg(feature = "ffmpeg")]
pub fn init_video() {
    video_rs::init().expect("failed to initialise FFmpeg via video-rs");
}

#[cfg(not(feature = "ffmpeg"))]
pub fn init_video() {
    panic!(
        "shade-io was compiled without the `ffmpeg` feature. \
         Install system FFmpeg and rebuild with the `ffmpeg` feature enabled."
    );
}
