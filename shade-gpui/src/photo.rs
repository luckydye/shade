use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use gpui::{RenderImage, SharedString};
use image::{imageops::FilterType, Frame, ImageBuffer, RgbaImage};
use smallvec::SmallVec;

pub const PREVIEW_MAX_DIM: u32 = 1200;
pub const THUMB_MAX_DIM: u32 = 240;

pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "tif", "tiff", "exr", "dng", "cr3", "arw", "nef",
];

pub struct Photo {
    pub path: PathBuf,
    pub name: SharedString,
    pub preview_rgba: Arc<Vec<u8>>,
    pub preview_w: u32,
    pub preview_h: u32,
    pub thumb: Arc<RenderImage>,
}

/// Decode a photo into a preview buffer and a thumbnail. Blocking; run it on
/// a background executor.
pub fn load_photo(path: &Path) -> anyhow::Result<Photo> {
    let (preview, pw, ph) = shade_io::load_image_preview(path, PREVIEW_MAX_DIM)?;
    let (thumb, tw, th) = fit_within(&preview, pw, ph, THUMB_MAX_DIM);
    let name = path
        .file_name()
        .with_context(|| format!("{} has no file name", path.display()))?
        .to_string_lossy()
        .to_string();
    Ok(Photo {
        path: path.to_path_buf(),
        name: name.into(),
        preview_rgba: Arc::new(preview),
        preview_w: pw,
        preview_h: ph,
        thumb: render_image_from_rgba(thumb, tw, th),
    })
}

pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

pub fn fit_within(rgba: &[u8], w: u32, h: u32, max_dim: u32) -> (Vec<u8>, u32, u32) {
    let m = w.max(h);
    if m <= max_dim {
        return (rgba.to_vec(), w, h);
    }
    let scale = max_dim as f32 / m as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let img: RgbaImage =
        ImageBuffer::from_raw(w, h, rgba.to_vec()).expect("rgba buffer does not match its size");
    let resized = image::imageops::resize(&img, nw, nh, FilterType::Triangle);
    (resized.into_raw(), nw, nh)
}

/// Wrap tightly packed RGBA8 pixels as a gpui image (gpui expects BGRA).
pub fn render_image_from_rgba(mut rgba: Vec<u8>, w: u32, h: u32) -> Arc<RenderImage> {
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let buf: RgbaImage =
        ImageBuffer::from_raw(w, h, rgba).expect("rgba buffer does not match its size");
    Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(buf), 1)))
}
