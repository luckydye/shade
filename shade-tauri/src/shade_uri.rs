use crate::image_loaders::{load_camera_thumbnail_from_tauri, load_thumbnail_bytes};
use tauri::Manager;

pub(crate) fn shade_uri_not_found() -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(404)
        .header("Access-Control-Allow-Origin", "*")
        .body(Vec::new())
        .unwrap()
}
pub(crate) fn shade_uri_error(
    message: impl AsRef<str>,
) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(500)
        .header("Access-Control-Allow-Origin", "*")
        .body(message.as_ref().as_bytes().to_vec())
        .unwrap()
}
pub(crate) fn detect_thumb_mime(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 3 && &bytes[0..3] == b"\xff\xd8\xff" {
        "image/jpeg"
    } else if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        "image/png"
    } else if bytes.len() >= 4 && &bytes[0..4] == b"RIFF" {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}
pub(crate) fn shade_uri_ok(bytes: Vec<u8>) -> tauri::http::Response<Vec<u8>> {
    let mime = detect_thumb_mime(&bytes);
    tauri::http::Response::builder()
        .status(200)
        .header("Content-Type", mime)
        .header("Access-Control-Allow-Origin", "*")
        // Edit fingerprint is in the URL — safe to cache aggressively.
        .header("Cache-Control", "public, max-age=31536000, immutable")
        .body(bytes)
        .unwrap()
}
/// Dispatch a `shade://` request. Supported URIs:
///
/// * `shade://localhost/thumb/<path>?edit=<fingerprint>` — local image / library thumb
/// * `shade://localhost/thumb/peer/<peer_id>/<path>?edit=<fingerprint>` — peer thumb
/// * `shade://localhost/thumb/camera/<host>/<path>` — camera thumb (no fingerprint)
pub async fn serve_shade_uri<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let uri = request.uri();
    // Tauri rewrites the URI; the original path is available via `.path()`.
    // Strip leading `/`, and tolerate older `shade://thumb/...` URLs where
    // `thumb` was parsed as the authority instead of part of the path.
    let path = uri.path().trim_start_matches('/');
    let legacy_authority = uri.authority().and_then(|authority| {
        let authority = authority.as_str();
        if authority.is_empty()
            || authority.eq_ignore_ascii_case("localhost")
            || authority.eq_ignore_ascii_case("shade.localhost")
        {
            None
        } else {
            Some(authority)
        }
    });
    let raw_path_owned;
    let raw_path = if let Some(authority) = legacy_authority {
        raw_path_owned = if path.is_empty() {
            authority.to_string()
        } else {
            format!("{authority}/{path}")
        };
        raw_path_owned.as_str()
    } else {
        path
    };
    if let Some(encoded_request_id) = raw_path.strip_prefix("thumb-cancel/") {
        let request_id = match urlencoding_decode(encoded_request_id) {
            Ok(id) => id,
            Err(_) => return shade_uri_not_found(),
        };
        cancel_thumbnail_request(app, &request_id);
        return tauri::http::Response::builder()
            .status(204)
            .header("Access-Control-Allow-Origin", "*")
            .body(Vec::new())
            .unwrap();
    }
    let request_id = thumbnail_request_id(uri.query());
    // Detect prefix to decide route.
    if let Some(rest) = raw_path
        .strip_prefix("thumb/peer/")
        .or_else(|| raw_path.strip_prefix("peer/"))
    {
        let (peer_id, encoded_path) = match rest.split_once('/') {
            Some(pair) => pair,
            None => return shade_uri_not_found(),
        };
        let decoded = match urlencoding_decode(encoded_path) {
            Ok(p) => p,
            Err(_) => return shade_uri_not_found(),
        };
        // Route through the shared thumbnail pipeline (cache + progress +
        // cancellation) via a synthetic `peer://` path, instead of fetching
        // from the peer directly. `modified_at` (if supplied) busts the cache.
        let modified_at = thumbnail_modified_at(uri.query());
        let synthetic = crate::image_loaders::peer_thumbnail_cache_path(
            peer_id,
            &decoded,
            modified_at,
        );
        return match with_thumbnail_cancellation(app, request_id, async {
            load_thumbnail_bytes(app.clone(), &synthetic).await
        })
        .await
        {
            Ok(bytes) => shade_uri_ok(bytes),
            Err(error) => {
                eprintln!("peer thumbnail failed uri={uri} error={error}");
                shade_uri_error(error)
            }
        };
    }
    if let Some(rest) = raw_path
        .strip_prefix("thumb/camera/")
        .or_else(|| raw_path.strip_prefix("camera/"))
    {
        let (host, encoded_path) = match rest.split_once('/') {
            Some(pair) => pair,
            None => return shade_uri_not_found(),
        };
        let decoded = match urlencoding_decode(encoded_path) {
            Ok(p) => p,
            Err(_) => return shade_uri_not_found(),
        };
        return match with_thumbnail_cancellation(app, request_id, async {
            load_camera_thumbnail_from_tauri(app, host, &decoded).await
        })
        .await
        {
            Ok(bytes) => shade_uri_ok(bytes),
            Err(error) => {
                eprintln!(
                    "camera thumbnail failed uri={uri} decoded={decoded} error={error}"
                );
                shade_uri_error(error)
            }
        };
    }
    if let Some(rest) = raw_path
        .strip_prefix("thumb/")
        .or_else(|| Some(raw_path).filter(|p| !p.is_empty()))
    {
        let decoded = match urlencoding_decode(rest) {
            Ok(p) => p,
            Err(_) => return shade_uri_not_found(),
        };
        return match with_thumbnail_cancellation(app, request_id, async {
            load_thumbnail_bytes(app.clone(), &decoded).await
        })
        .await
        {
            Ok(bytes) => shade_uri_ok(bytes),
            Err(error) => {
                eprintln!("thumbnail failed uri={uri} decoded={decoded} error={error}");
                shade_uri_error(error)
            }
        };
    }
    shade_uri_not_found()
}

fn thumbnail_request_id(query: Option<&str>) -> Option<String> {
    query.and_then(|query| {
        query.split('&').find_map(|part| {
            let (key, value) = part.split_once('=')?;
            if key == "request_id" {
                urlencoding_decode(value).ok()
            } else {
                None
            }
        })
    })
}

/// Reads the `mt` (modified-at, ms since epoch) query param used to cache-bust
/// peer thumbnails when the peer's source image changes.
fn thumbnail_modified_at(query: Option<&str>) -> Option<u64> {
    query.and_then(|query| {
        query.split('&').find_map(|part| {
            let (key, value) = part.split_once('=')?;
            if key == "mt" {
                value.parse::<u64>().ok()
            } else {
                None
            }
        })
    })
}

fn cancel_thumbnail_request<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    request_id: &str,
) {
    let registry = app.state::<crate::ThumbnailCancellationRegistry>();
    let sender = registry
        .0
        .lock()
        .expect("thumbnail cancellation registry lock poisoned")
        .remove(request_id);
    if let Some(sender) = sender {
        let _ = sender.send(());
    }
}

async fn with_thumbnail_cancellation<R, F>(
    app: &tauri::AppHandle<R>,
    request_id: Option<String>,
    future: F,
) -> Result<Vec<u8>, String>
where
    R: tauri::Runtime,
    F: std::future::Future<Output = Result<Vec<u8>, String>>,
{
    let Some(request_id) = request_id else {
        return future.await;
    };
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    {
        let registry = app.state::<crate::ThumbnailCancellationRegistry>();
        registry
            .0
            .lock()
            .expect("thumbnail cancellation registry lock poisoned")
            .insert(request_id.clone(), cancel_tx);
    }
    let result = tokio::select! {
        result = future => result,
        _ = cancel_rx => Err("thumbnail request cancelled".to_string()),
    };
    let registry = app.state::<crate::ThumbnailCancellationRegistry>();
    registry
        .0
        .lock()
        .expect("thumbnail cancellation registry lock poisoned")
        .remove(&request_id);
    result
}
pub(crate) fn urlencoding_decode(
    input: &str,
) -> Result<String, std::string::FromUtf8Error> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out)
}
