use crate::file_fingerprint::{fingerprint_from_bytes, fingerprint_local};
use crate::library_source::{parse_ccapi_media_path, parse_s3_media_path};
use crate::{
    load_image_bytes_f32_with_info, load_image_f32_with_info, picture_display_name,
    SourceImageInfo,
};
use shade_lib::FloatImage;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct OpenedImage {
    pub fingerprint: String,
    pub source_name: Option<String>,
    pub image: FloatImage,
    pub info: SourceImageInfo,
}

pub fn panic_payload_message(payload: Box<dyn std::any::Any + Send>) -> String {
    match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => match payload.downcast::<&'static str>() {
            Ok(message) => (*message).to_string(),
            Err(_) => "panic without message".to_string(),
        },
    }
}

/// Decode encoded image bytes, converting decoder panics into errors.
pub fn decode_image_bytes_with_info(
    bytes: &[u8],
    name_hint: Option<&str>,
) -> Result<(FloatImage, SourceImageInfo), String> {
    catch_unwind(AssertUnwindSafe(|| {
        load_image_bytes_f32_with_info(bytes, name_hint)
    }))
    .map_err(|payload| {
        format!("image decode panicked: {}", panic_payload_message(payload))
    })?
    .map_err(|e| e.to_string())
}

/// Blocking: decode and fingerprint a local image file.
pub fn open_local_image(path: &str) -> Result<OpenedImage, String> {
    let source = Path::new(path);
    let (image, info) =
        load_image_f32_with_info(source).map_err(|error| error.to_string())?;
    Ok(OpenedImage {
        fingerprint: fingerprint_local(source)
            .map_err(|error| error.to_string())?
            .fingerprint
            .to_hex(),
        source_name: Some(path.to_string()),
        image,
        info,
    })
}

pub async fn load_picture_bytes<CameraImage, CameraFuture, S3Image, S3Future>(
    picture_id: &str,
    load_camera_image: CameraImage,
    load_s3_image: S3Image,
) -> Result<Vec<u8>, String>
where
    CameraImage: Fn(String, String) -> CameraFuture,
    CameraFuture: std::future::Future<Output = Result<Vec<u8>, String>>,
    S3Image: Fn(String) -> S3Future,
    S3Future: std::future::Future<Output = Result<Vec<u8>, String>>,
{
    if picture_id.starts_with("ccapi://") {
        let (host, file_path) = parse_ccapi_media_path(picture_id)?;
        return load_camera_image(host.to_string(), file_path.to_string()).await;
    }
    if picture_id.starts_with("s3://") {
        let _ = parse_s3_media_path(picture_id)?;
        return load_s3_image(picture_id.to_string()).await;
    }
    std::fs::read(picture_id).map_err(|error| error.to_string())
}

pub async fn open_image<CameraImage, CameraFuture, S3Image, S3Future>(
    path: &str,
    load_camera_image: CameraImage,
    load_s3_image: S3Image,
) -> Result<OpenedImage, String>
where
    CameraImage: Fn(String, String) -> CameraFuture,
    CameraFuture: std::future::Future<Output = Result<Vec<u8>, String>>,
    S3Image: Fn(String) -> S3Future,
    S3Future: std::future::Future<Output = Result<Vec<u8>, String>>,
{
    let display_name = if path.starts_with("ccapi://") {
        picture_display_name(parse_ccapi_media_path(path)?.1)
    } else if path.starts_with("s3://") {
        picture_display_name(parse_s3_media_path(path)?.1)
    } else {
        return open_local_image(path);
    };
    let bytes = load_picture_bytes(path, &load_camera_image, &load_s3_image).await?;
    let (image, info) = load_image_bytes_f32_with_info(&bytes, Some(&display_name))
        .map_err(|error| error.to_string())?;
    Ok(OpenedImage {
        fingerprint: fingerprint_from_bytes(&bytes).to_hex(),
        source_name: Some(path.to_string()),
        image,
        info,
    })
}
