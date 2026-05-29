use crate::file_fingerprint::fingerprint_from_bytes;
use crate::library_source::{parse_ccapi_media_path, parse_s3_media_path};
use crate::thumbnail_queue::{ThumbnailJob, ThumbnailQueue};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct LoadedThumbnail {
    pub bytes: Vec<u8>,
    pub fingerprint: Option<String>,
}

pub type ThumbnailResponseSender =
    tokio::sync::oneshot::Sender<Result<LoadedThumbnail, String>>;

impl crate::thumbnail_queue::QueuedResponse for ThumbnailResponseSender {
    fn is_abandoned(&self) -> bool {
        // The receiver is dropped when the request future is dropped — i.e. the
        // thumbnail was cancelled (scrolled out of view) or already errored out.
        self.is_closed()
    }
}

pub fn generate_desktop_thumbnail(path: &str) -> Result<LoadedThumbnail, String> {
    let source = Path::new(path);
    let encoded = std::fs::read(source).map_err(|error| error.to_string())?;
    let fingerprint = fingerprint_from_bytes(&encoded).to_hex();
    let (pixels, width, height) = crate::load_image_bytes(
        &encoded,
        source.file_name().and_then(|name| name.to_str()),
    )
    .map_err(|error| error.to_string())?;
    let img = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or("failed to wrap pixels in RgbaImage")?;
    let thumb = image::DynamicImage::ImageRgba8(img).thumbnail(320, 320);
    let mut jpeg = Vec::new();
    thumb
        .write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .map_err(|error| error.to_string())?;
    Ok(LoadedThumbnail {
        bytes: jpeg,
        fingerprint: Some(fingerprint),
    })
}

pub fn spawn_thumbnail_workers(
    worker_count: usize,
) -> Arc<ThumbnailQueue<ThumbnailResponseSender>> {
    let queue = Arc::new(ThumbnailQueue::<ThumbnailResponseSender>::new());
    for worker_idx in 0..worker_count {
        let worker_queue = queue.clone();
        std::thread::Builder::new()
            .name(format!("shade-thumbnail-{worker_idx}"))
            .spawn(move || loop {
                let job = worker_queue.pop_latest();
                let responses: Vec<_> = job
                    .responses
                    .into_iter()
                    .filter(|response| !response.is_closed())
                    .collect();
                if responses.is_empty() {
                    continue;
                }
                let result = generate_desktop_thumbnail(&job.path);
                for response in responses {
                    let _ = response.send(result.clone());
                }
            })
            .expect("failed to spawn thumbnail worker thread");
    }
    queue
}

pub async fn load_thumbnail_bytes<
    CameraThumbnail,
    CameraFuture,
    S3Thumbnail,
    S3Future,
    PeerThumbnail,
    PeerFuture,
    PhotoThumbnail,
    PhotoFuture,
>(
    picture_id: &str,
    thumbnail_queue: &ThumbnailQueue<ThumbnailResponseSender>,
    load_camera_thumbnail: CameraThumbnail,
    load_s3_thumbnail: S3Thumbnail,
    load_peer_thumbnail: PeerThumbnail,
    load_photo_thumbnail: PhotoThumbnail,
) -> Result<LoadedThumbnail, String>
where
    CameraThumbnail: Fn(String, String) -> CameraFuture,
    CameraFuture: std::future::Future<Output = Result<Vec<u8>, String>>,
    S3Thumbnail: Fn(String) -> S3Future,
    S3Future: std::future::Future<Output = Result<Vec<u8>, String>>,
    PeerThumbnail: Fn(String) -> PeerFuture,
    PeerFuture: std::future::Future<Output = Result<Vec<u8>, String>>,
    PhotoThumbnail: Fn(String) -> PhotoFuture,
    PhotoFuture: std::future::Future<Output = Result<Option<Vec<u8>>, String>>,
{
    if picture_id.starts_with("ccapi://") {
        let (host, file_path) = parse_ccapi_media_path(picture_id)?;
        return load_camera_thumbnail(host.to_string(), file_path.to_string())
            .await
            .map(|bytes| LoadedThumbnail {
                bytes,
                fingerprint: None,
            });
    }
    if picture_id.starts_with("s3://") {
        let _ = parse_s3_media_path(picture_id)?;
        return load_s3_thumbnail(picture_id.to_string())
            .await
            .map(|bytes| LoadedThumbnail {
                bytes,
                fingerprint: None,
            });
    }
    if picture_id.starts_with("peer://") {
        let _ = crate::library_source::parse_peer_media_path(picture_id)?;
        return load_peer_thumbnail(picture_id.to_string())
            .await
            .map(|bytes| LoadedThumbnail {
                bytes,
                fingerprint: None,
            });
    }
    if let Some(bytes) = load_photo_thumbnail(picture_id.to_string()).await? {
        return Ok(LoadedThumbnail {
            bytes,
            fingerprint: None,
        });
    }
    let (response_tx, response_rx) = tokio::sync::oneshot::channel();
    thumbnail_queue.push(ThumbnailJob {
        path: picture_id.to_owned(),
        response: response_tx,
    });
    response_rx.await.map_err(|error| error.to_string())?
}
