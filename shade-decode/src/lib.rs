//! Lightweight image decoder & encoder for [`libshade`].
//!
//! Decodes camera RAW (CR2, CR3, NEF, ARW, RAF, ORF, RW2, DNG, …), OpenEXR,
//! JPEG, PNG, TIFF, and WebP into [`libshade::FloatImage`] (RGBA `f32` in the
//! ACEScct working space) with EXIF orientation and ICC color-space detection
//! applied, plus fast preview decoding and PNG/JPEG/TIFF/WebP encoding.

use anyhow::{anyhow, Context, Result};
use exif::{In, Tag};
use exr::meta::{attribute::SampleType, MetaData};
use exr::prelude::{ReadChannels, ReadLayers};
use image::{ColorType, DynamicImage, ImageEncoder, ImageFormat};
use libshade::color::{
    from_acescct_f32, linear_srgb_lut_u16, linear_srgb_lut_u8, quantize_rgba_f32,
    to_acescct_f32,
};
use libshade::{ColorSpace, FloatImage};
#[cfg(feature = "raw")]
use rawler::{
    decoders::{Orientation as RawOrientation, RawDecodeParams},
    imgop::develop::{
        Intermediate as RawIntermediate, ProcessingStep as RawProcessingStep, RawDevelop,
    },
    rawsource::RawSource,
    RawImage,
};
use std::io::Cursor;
use std::path::Path;

const EXR_MAGIC: [u8; 4] = [0x76, 0x2f, 0x31, 0x01];

#[cfg(feature = "raw")]
const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "ari", "arw", "cr2", "cr3", "crm", "crw", "dcr", "dcs", "dng", "erf", "fff",
    "iiq", "kdc", "mef", "mos", "mrw", "nef", "nrw", "orf", "ori", "pef", "qtk", "raf",
    "raw", "rw2", "rwl", "srw", "x3f",
];

/// Metadata detected while decoding a source image.
#[derive(Clone, Debug)]
pub struct SourceImageInfo {
    /// Human-readable bit-depth label (e.g. `"8-bit"`, `"16-bit"`, `"14-bit RAW"`, `"16-bit float"`).
    pub bit_depth: String,
    /// Detected source color space before conversion to ACEScct.
    pub color_space: ColorSpace,
}

/// Decode an image file on disk (Camera RAW, OpenEXR, JPEG, PNG, TIFF, WebP)
/// into an ACEScct [`FloatImage`].
pub fn decode_file(path: &Path) -> Result<(FloatImage, SourceImageInfo)> {
    load_image_f32_with_info(path)
}

/// Decode encoded image bytes (Camera RAW, OpenEXR, JPEG, PNG, TIFF, WebP)
/// into an ACEScct [`FloatImage`].
pub fn decode_bytes(
    bytes: &[u8],
    name_hint: Option<&str>,
) -> Result<(FloatImage, SourceImageInfo)> {
    load_image_bytes_f32_with_info(bytes, name_hint)
}

/// Load an image from disk and return raw RGBA8 bytes along with dimensions.
/// Pixels are returned as-is (still in the source colour space / gamma).
pub fn load_image(path: &Path) -> Result<(Vec<u8>, u32, u32)> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("Cannot read file: {}", path.display()))?;
    load_image_bytes(&bytes, path.file_name().and_then(|name| name.to_str()))
        .with_context(|| format!("Failed to decode image: {}", path.display()))
}

/// Load a downscaled preview of an image on disk fitting within `max_dim`.
pub fn load_image_preview(path: &Path, max_dim: u32) -> Result<(Vec<u8>, u32, u32)> {
    assert!(max_dim > 0, "max_dim must be > 0");
    let bytes = std::fs::read(path)
        .with_context(|| format!("Cannot read file: {}", path.display()))?;
    load_image_bytes_preview(
        &bytes,
        path.file_name().and_then(|name| name.to_str()),
        max_dim,
    )
    .with_context(|| format!("Failed to decode image preview: {}", path.display()))
}

/// Decode an image to fit within `max_dim`, as cheaply as the format allows:
/// a JPEG is decoded at a reduced scale, a camera raw file shows an image it
/// embeds (the full develop only when none covers `max_dim`).
pub fn load_image_bytes_preview(
    bytes: &[u8],
    name_hint: Option<&str>,
    max_dim: u32,
) -> Result<(Vec<u8>, u32, u32)> {
    assert!(max_dim > 0, "max_dim must be > 0");
    let raw = is_camera_raw(name_hint, bytes);
    let embedded = match raw {
        true => raw_embedded_preview(bytes, name_hint, max_dim)?,
        false => None,
    };
    let img = match embedded {
        Some(preview) => preview,
        None if is_exr(name_hint, bytes) || raw => {
            let (pixels, width, height) = load_image_bytes(bytes, name_hint)?;
            return Ok(resize_rgba_within(pixels, width, height, max_dim));
        }
        None => apply_orientation(
            match image::guess_format(bytes) {
                Ok(ImageFormat::Jpeg) => decode_jpeg_scaled(bytes, max_dim)?,
                _ => image::load_from_memory(bytes).context("Failed to decode image bytes")?,
            },
            read_orientation(&mut Cursor::new(bytes))?,
        ),
    };
    let rgba = img.thumbnail(max_dim, max_dim).to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok((rgba.into_raw(), width, height))
}

#[cfg(feature = "raw")]
fn raw_embedded_preview(
    bytes: &[u8],
    name_hint: Option<&str>,
    max_dim: u32,
) -> Result<Option<DynamicImage>> {
    let source = match name_hint {
        Some(name) => RawSource::new_from_slice(bytes).with_path(name),
        None => RawSource::new_from_slice(bytes),
    };
    let params = RawDecodeParams::default();
    let decoder = rawler::get_decoder(&source).context("unsupported RAW file")?;
    let covers = |image: &DynamicImage| image.width().max(image.height()) >= max_dim;
    let thumbnail = decoder
        .thumbnail_image(&source, &params)
        .context("failed to read the RAW thumbnail")?
        .filter(covers);
    let embedded = match thumbnail {
        Some(thumbnail) => Some(thumbnail),
        None => decoder
            .preview_image(&source, &params)
            .context("failed to read the RAW preview")?
            .filter(covers),
    };
    let Some(preview) = embedded else {
        return Ok(None);
    };
    let orientation = decoder
        .raw_metadata(&source, &params)
        .context("failed to read RAW metadata")?
        .exif
        .orientation;
    Ok(Some(apply_orientation(preview, orientation.map(u32::from))))
}

#[cfg(not(feature = "raw"))]
fn raw_embedded_preview(
    _bytes: &[u8],
    _name_hint: Option<&str>,
    _max_dim: u32,
) -> Result<Option<DynamicImage>> {
    Ok(None)
}

/// Decode a JPEG at the smallest of its built-in scales (1/8 … 1) that still
/// covers `max_dim` on both sides.
fn decode_jpeg_scaled(bytes: &[u8], max_dim: u32) -> Result<DynamicImage> {
    let side = u16::try_from(max_dim).unwrap_or(u16::MAX);
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    decoder.read_info().context("Failed to read JPEG header")?;
    let (width, height) = decoder.scale(side, side).context("Failed to scale JPEG")?;
    let pixels = decoder.decode().context("Failed to decode JPEG")?;
    let format = decoder.info().expect("info is read before decoding").pixel_format;
    let (width, height) = (u32::from(width), u32::from(height));
    let wrong_size = || anyhow!("JPEG decoded to an unexpected size");
    Ok(match format {
        jpeg_decoder::PixelFormat::RGB24 => DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(width, height, pixels).ok_or_else(wrong_size)?,
        ),
        jpeg_decoder::PixelFormat::L8 => DynamicImage::ImageLuma8(
            image::GrayImage::from_raw(width, height, pixels).ok_or_else(wrong_size)?,
        ),
        jpeg_decoder::PixelFormat::L16 | jpeg_decoder::PixelFormat::CMYK32 => {
            image::load_from_memory(bytes).context("Failed to decode image bytes")?
        }
    })
}

/// Decode encoded image bytes into sRGB RGBA8 pixels and dimensions.
pub fn load_image_bytes(
    bytes: &[u8],
    name_hint: Option<&str>,
) -> Result<(Vec<u8>, u32, u32)> {
    if is_exr(name_hint, bytes) || is_camera_raw(name_hint, bytes) {
        let (image, _info) = load_image_bytes_f32_with_info(bytes, name_hint)?;
        let mut pixels = image.pixels.to_vec();
        from_acescct_f32(&mut pixels, &ColorSpace::Srgb);
        return Ok((quantize_rgba_f32(&pixels), image.width, image.height));
    }
    let img = apply_orientation(
        image::load_from_memory(bytes).context("Failed to decode image bytes")?,
        read_orientation(&mut Cursor::new(bytes))?,
    );
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok((rgba.into_raw(), width, height))
}

/// Decode an image file on disk into an ACEScct [`FloatImage`] and metadata.
pub fn load_image_f32_with_info(path: &Path) -> Result<(FloatImage, SourceImageInfo)> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("Cannot read file: {}", path.display()))?;
    load_image_bytes_f32_with_info(
        &bytes,
        path.file_name().and_then(|name| name.to_str()),
    )
    .with_context(|| format!("Failed to decode image: {}", path.display()))
}

/// Decode encoded image bytes into an ACEScct [`FloatImage`] and metadata.
pub fn load_image_bytes_f32_with_info(
    bytes: &[u8],
    name_hint: Option<&str>,
) -> Result<(FloatImage, SourceImageInfo)> {
    if is_exr(name_hint, bytes) {
        let image = working_space_image(decode_exr_f32(bytes)?, &ColorSpace::LinearSrgb);
        return Ok((
            image,
            SourceImageInfo {
                bit_depth: detect_exr_bit_depth(bytes)?,
                color_space: ColorSpace::LinearSrgb,
            },
        ));
    }

    #[cfg(feature = "raw")]
    if is_camera_raw(name_hint, bytes) {
        let raw_source = match name_hint {
            Some(name) => RawSource::new_from_slice(bytes).with_path(name),
            None => RawSource::new_from_slice(bytes),
        };
        let raw_image = rawler::decode(&raw_source, &RawDecodeParams::default())
            .context("RAW decode failed")?;
        let bit_depth = format!("{}-bit RAW", raw_image.bps);
        let image = working_space_image(
            develop_raw_image_linear_srgb(&raw_image)?,
            &ColorSpace::LinearSrgb,
        );
        return Ok((
            image,
            SourceImageInfo {
                bit_depth,
                color_space: ColorSpace::Srgb,
            },
        ));
    }

    let ext = name_hint
        .and_then(|name| Path::new(name).extension())
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let color_space = match ext.as_str() {
        "jpg" | "jpeg" => detect_jpeg_colorspace(bytes),
        "png" => detect_png_colorspace(bytes),
        _ => ColorSpace::Unknown,
    };

    let image = apply_orientation(
        image::load_from_memory(bytes).context("Failed to decode image bytes")?,
        read_orientation(&mut Cursor::new(bytes))?,
    );
    let color_type = image.color();
    let bit_depth = decoder_color_type_label(color_type);
    Ok((
        into_linear_float_image(image, color_type, &color_space),
        SourceImageInfo {
            bit_depth: bit_depth.to_string(),
            color_space,
        },
    ))
}

/// Save raw RGBA8 bytes to a file (format inferred from extension: png, jpg, tiff, webp).
pub fn save_image(path: &Path, data: &[u8], width: u32, height: u32) -> Result<()> {
    let expected = (width * height * 4) as usize;
    if data.len() != expected {
        return Err(anyhow!(
            "save_image: expected {} bytes, got {}",
            expected,
            data.len()
        ));
    }
    let img = image::RgbaImage::from_raw(width, height, data.to_vec())
        .ok_or_else(|| anyhow!("save_image: failed to construct RgbaImage"))?;
    let dyn_img = DynamicImage::ImageRgba8(img);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let format = match ext.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "tif" | "tiff" => ImageFormat::Tiff,
        "webp" => ImageFormat::WebP,
        other => {
            return Err(anyhow!(
                "Unsupported output format: '.{}'. Use png, jpg, tiff, or webp.",
                other
            ))
        }
    };
    if format == ImageFormat::Jpeg {
        dyn_img
            .to_rgb8()
            .save_with_format(path, format)
            .with_context(|| format!("Failed to save image to {}", path.display()))?;
    } else {
        dyn_img
            .save_with_format(path, format)
            .with_context(|| format!("Failed to save image to {}", path.display()))?;
    }
    Ok(())
}

/// Encode sRGB RGBA8 pixels as a PNG byte vector.
pub fn encode_png(rgba8: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(rgba8, width, height, image::ExtendedColorType::Rgba8)
        .context("failed to encode PNG")?;
    Ok(out)
}

/// Save sRGB RGBA8 pixels to a PNG file.
pub fn save_png(path: &Path, rgba8: &[u8], width: u32, height: u32) -> Result<()> {
    let bytes = encode_png(rgba8, width, height)?;
    std::fs::write(path, bytes)
        .with_context(|| format!("failed to write {}", path.display()))
}

/// Encode sRGB RGBA8 pixels as a JPEG byte vector (`quality`: `1..=100`).
pub fn encode_jpeg(rgba8: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>> {
    let rgb: Vec<u8> = rgba8
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .context("failed to encode JPEG")?;
    Ok(out)
}

/// Save sRGB RGBA8 pixels to a JPEG file (`quality`: `1..=100`).
pub fn save_jpeg(
    path: &Path,
    rgba8: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<()> {
    let bytes = encode_jpeg(rgba8, width, height, quality)?;
    std::fs::write(path, bytes)
        .with_context(|| format!("failed to write {}", path.display()))
}

// ── Internal helpers ──────────────────────────────────────────────────────────

fn read_orientation<R: std::io::BufRead + std::io::Seek>(
    reader: &mut R,
) -> Result<Option<u32>> {
    match exif::Reader::new().read_from_container(reader) {
        Ok(exif) => Ok(exif
            .get_field(Tag::Orientation, In::PRIMARY)
            .and_then(|field| field.value.get_uint(0))),
        Err(exif::Error::NotFound(_)) => Ok(None),
        Err(err) => Err(anyhow!(err)).context("Failed to read EXIF orientation"),
    }
}

fn apply_orientation(image: DynamicImage, orientation: Option<u32>) -> DynamicImage {
    match orientation.unwrap_or(1) {
        1 => image,
        2 => image.fliph(),
        3 => image.rotate180(),
        4 => image.flipv(),
        5 => image.rotate90().fliph(),
        6 => image.rotate90(),
        7 => image.rotate270().fliph(),
        8 => image.rotate270(),
        _ => image,
    }
}

#[cfg(feature = "raw")]
fn raw_orientation_to_exif(orientation: RawOrientation) -> Option<u32> {
    match orientation {
        RawOrientation::Unknown => None,
        RawOrientation::Normal => Some(1),
        RawOrientation::HorizontalFlip => Some(2),
        RawOrientation::Rotate180 => Some(3),
        RawOrientation::VerticalFlip => Some(4),
        RawOrientation::Transpose => Some(5),
        RawOrientation::Rotate90 => Some(6),
        RawOrientation::Transverse => Some(7),
        RawOrientation::Rotate270 => Some(8),
    }
}

fn resize_rgba_within(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    max_dim: u32,
) -> (Vec<u8>, u32, u32) {
    let current_max = width.max(height);
    if current_max <= max_dim {
        return (rgba, width, height);
    }
    let scale = max_dim as f32 / current_max as f32;
    let target_width = ((width as f32 * scale).round() as u32).max(1);
    let target_height = ((height as f32 * scale).round() as u32).max(1);
    let image = image::RgbaImage::from_raw(width, height, rgba)
        .expect("decoded rgba buffer size must match dimensions");
    let resized = image::imageops::resize(
        &image,
        target_width,
        target_height,
        image::imageops::FilterType::Triangle,
    );
    (resized.into_raw(), target_width, target_height)
}

fn is_exr(name_hint: Option<&str>, bytes: &[u8]) -> bool {
    name_hint
        .and_then(|name| Path::new(name).extension())
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exr"))
        || bytes.starts_with(&EXR_MAGIC)
}

#[cfg(feature = "raw")]
fn is_camera_raw(name_hint: Option<&str>, bytes: &[u8]) -> bool {
    let has_raw_extension = name_hint
        .and_then(|name| Path::new(name).extension())
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            RAW_EXTENSIONS
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        });
    has_raw_extension || is_cr3(bytes)
}

#[cfg(not(feature = "raw"))]
fn is_camera_raw(_name_hint: Option<&str>, _bytes: &[u8]) -> bool {
    false
}

#[cfg(feature = "raw")]
fn is_cr3(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    bytes[4..8] == *b"ftyp" && matches!(&bytes[8..12], b"cr3 " | b"crx ")
}

fn decode_exr_f32(bytes: &[u8]) -> Result<FloatImage> {
    struct ExrPixels {
        width: usize,
        data: Vec<f32>,
    }

    let image = exr::prelude::read()
        .no_deep_data()
        .largest_resolution_level()
        .rgba_channels(
            |resolution, _channels| ExrPixels {
                width: resolution.width(),
                data: vec![0.0; resolution.area() * 4],
            },
            |pixels: &mut ExrPixels, position, (r, g, b, a): (f32, f32, f32, f32)| {
                let base = (position.y() * pixels.width + position.x()) * 4;
                pixels.data[base] = r;
                pixels.data[base + 1] = g;
                pixels.data[base + 2] = b;
                pixels.data[base + 3] = a;
            },
        )
        .first_valid_layer()
        .all_attributes()
        .from_buffered(Cursor::new(bytes))
        .context("EXR decode failed")?;

    Ok(FloatImage {
        pixels: image.layer_data.channel_data.pixels.data.into(),
        width: u32::try_from(image.layer_data.size.width())
            .context("EXR width exceeds u32")?,
        height: u32::try_from(image.layer_data.size.height())
            .context("EXR height exceeds u32")?,
    })
}

fn detect_exr_bit_depth(bytes: &[u8]) -> Result<String> {
    let meta = MetaData::read_from_buffered(Cursor::new(bytes), false)
        .context("EXR metadata read failed")?;
    let channels = &meta
        .headers
        .first()
        .ok_or_else(|| anyhow!("EXR has no headers"))?
        .channels;
    let sample_type = channels.uniform_sample_type.unwrap_or_else(|| {
        channels
            .list
            .first()
            .map(|channel| channel.sample_type)
            .unwrap_or(SampleType::F32)
    });
    Ok(match sample_type {
        SampleType::F16 => "16-bit float".to_string(),
        SampleType::F32 => "32-bit float".to_string(),
        SampleType::U32 => "32-bit integer".to_string(),
    })
}

fn into_linear_float_image(
    image: DynamicImage,
    color_type: ColorType,
    color_space: &ColorSpace,
) -> FloatImage {
    match (color_type, color_space) {
        (
            ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8,
            ColorSpace::Srgb | ColorSpace::Unknown,
        ) => rgba8_to_linear_float_image(image.into_rgba8()),
        (
            ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16,
            ColorSpace::Srgb | ColorSpace::Unknown,
        ) => rgba16_to_linear_float_image(image.into_rgba16(), color_space),
        _ => {
            let rgba = image.into_rgba32f();
            let (width, height) = rgba.dimensions();
            let mut pixels = rgba.into_raw();
            to_acescct_f32(&mut pixels, color_space);
            FloatImage {
                pixels: pixels.into(),
                width,
                height,
            }
        }
    }
}

#[cfg(feature = "raw")]
fn develop_raw_image_linear_srgb(raw_image: &RawImage) -> Result<FloatImage> {
    let developed = RawDevelop {
        steps: vec![
            RawProcessingStep::Rescale,
            RawProcessingStep::Demosaic,
            RawProcessingStep::CropActiveArea,
            RawProcessingStep::WhiteBalance,
            RawProcessingStep::Calibrate,
            RawProcessingStep::CropDefault,
        ],
    }
    .develop_intermediate(raw_image)
    .context("RAW development failed")?;
    Ok(match developed {
        RawIntermediate::ThreeColor(image) => oriented_rgb_f32_to_float_image(
            image.width,
            image.height,
            image.data,
            raw_image.orientation,
        ),
        developed => into_linear_float_image_raw_srgb_oriented(
            developed.to_dynamic_image().ok_or_else(|| {
                anyhow!("RAW development produced an invalid image buffer")
            })?,
            raw_image.orientation,
        ),
    })
}

#[cfg(feature = "raw")]
fn into_linear_float_image_raw_srgb_oriented(
    image: DynamicImage,
    orientation: RawOrientation,
) -> FloatImage {
    match image {
        DynamicImage::ImageRgb16(image) => {
            oriented_rgb16_to_linear_float_image(image, orientation)
        }
        image => {
            let image = apply_orientation(image, raw_orientation_to_exif(orientation));
            let color_type = image.color();
            into_linear_float_image(image, color_type, &ColorSpace::Srgb)
        }
    }
}

fn rgba8_to_linear_float_image(image: image::RgbaImage) -> FloatImage {
    let (width, height) = image.dimensions();
    let linear_lut = linear_srgb_lut_u8();
    let mut pixels = image
        .into_raw()
        .chunks_exact(4)
        .flat_map(|rgba| {
            [
                linear_lut[rgba[0] as usize],
                linear_lut[rgba[1] as usize],
                linear_lut[rgba[2] as usize],
                rgba[3] as f32 / 255.0,
            ]
        })
        .collect::<Vec<_>>();
    to_acescct_f32(&mut pixels, &ColorSpace::LinearSrgb);
    FloatImage {
        pixels: pixels.into(),
        width,
        height,
    }
}

fn rgba16_to_linear_float_image(
    image: image::ImageBuffer<image::Rgba<u16>, Vec<u16>>,
    color_space: &ColorSpace,
) -> FloatImage {
    let (width, height) = image.dimensions();
    let mut pixels = match color_space {
        ColorSpace::Srgb | ColorSpace::Unknown => {
            let linear_lut = linear_srgb_lut_u16();
            image
                .into_raw()
                .chunks_exact(4)
                .flat_map(|rgba| {
                    [
                        linear_lut[rgba[0] as usize],
                        linear_lut[rgba[1] as usize],
                        linear_lut[rgba[2] as usize],
                        rgba[3] as f32 / 65535.0,
                    ]
                })
                .collect::<Vec<_>>()
        }
        _ => {
            let mut pixels = image
                .into_raw()
                .chunks_exact(4)
                .flat_map(|rgba| {
                    [
                        rgba[0] as f32 / 65535.0,
                        rgba[1] as f32 / 65535.0,
                        rgba[2] as f32 / 65535.0,
                        rgba[3] as f32 / 65535.0,
                    ]
                })
                .collect::<Vec<_>>();
            to_acescct_f32(&mut pixels, color_space);
            pixels
        }
    };
    if matches!(color_space, ColorSpace::Srgb | ColorSpace::Unknown) {
        to_acescct_f32(&mut pixels, &ColorSpace::LinearSrgb);
    }
    FloatImage {
        pixels: pixels.into(),
        width,
        height,
    }
}

#[cfg(feature = "raw")]
fn oriented_rgb_f32_to_float_image(
    src_width: usize,
    src_height: usize,
    src: Vec<[f32; 3]>,
    orientation: RawOrientation,
) -> FloatImage {
    let (width, height) = match orientation {
        RawOrientation::Transpose
        | RawOrientation::Rotate90
        | RawOrientation::Transverse
        | RawOrientation::Rotate270 => (src_height as u32, src_width as u32),
        _ => (src_width as u32, src_height as u32),
    };
    let mut pixels = vec![0.0; width as usize * height as usize * 4];
    let dst_width = width as usize;

    for sy in 0..src_height {
        for sx in 0..src_width {
            let (dx, dy) = match orientation {
                RawOrientation::Unknown | RawOrientation::Normal => (sx, sy),
                RawOrientation::HorizontalFlip => (src_width - 1 - sx, sy),
                RawOrientation::Rotate180 => (src_width - 1 - sx, src_height - 1 - sy),
                RawOrientation::VerticalFlip => (sx, src_height - 1 - sy),
                RawOrientation::Transpose => (sy, sx),
                RawOrientation::Rotate90 => (src_height - 1 - sy, sx),
                RawOrientation::Transverse => (src_height - 1 - sy, src_width - 1 - sx),
                RawOrientation::Rotate270 => (sy, src_width - 1 - sx),
            };
            let rgb = src[sy * src_width + sx];
            let dst_base = (dy * dst_width + dx) * 4;
            pixels[dst_base] = rgb[0];
            pixels[dst_base + 1] = rgb[1];
            pixels[dst_base + 2] = rgb[2];
            pixels[dst_base + 3] = 1.0;
        }
    }

    FloatImage {
        pixels: pixels.into(),
        width,
        height,
    }
}

#[cfg(feature = "raw")]
fn oriented_rgb16_to_linear_float_image(
    image: image::ImageBuffer<image::Rgb<u16>, Vec<u16>>,
    orientation: RawOrientation,
) -> FloatImage {
    let (src_width, src_height) = image.dimensions();
    let (width, height) = match orientation {
        RawOrientation::Transpose
        | RawOrientation::Rotate90
        | RawOrientation::Transverse
        | RawOrientation::Rotate270 => (src_height, src_width),
        _ => (src_width, src_height),
    };
    let src = image.into_raw();
    let mut pixels = vec![0.0; width as usize * height as usize * 4];
    let linear_lut = linear_srgb_lut_u16();
    let dst_width = width as usize;
    let src_width = src_width as usize;
    let src_height = src_height as usize;

    for sy in 0..src_height {
        for sx in 0..src_width {
            let (dx, dy) = match orientation {
                RawOrientation::Unknown | RawOrientation::Normal => (sx, sy),
                RawOrientation::HorizontalFlip => (src_width - 1 - sx, sy),
                RawOrientation::Rotate180 => (src_width - 1 - sx, src_height - 1 - sy),
                RawOrientation::VerticalFlip => (sx, src_height - 1 - sy),
                RawOrientation::Transpose => (sy, sx),
                RawOrientation::Rotate90 => (src_height - 1 - sy, sx),
                RawOrientation::Transverse => (src_height - 1 - sy, src_width - 1 - sx),
                RawOrientation::Rotate270 => (sy, src_width - 1 - sx),
            };
            let src_base = (sy * src_width + sx) * 3;
            let dst_base = (dy * dst_width + dx) * 4;
            pixels[dst_base] = linear_lut[src[src_base] as usize];
            pixels[dst_base + 1] = linear_lut[src[src_base + 1] as usize];
            pixels[dst_base + 2] = linear_lut[src[src_base + 2] as usize];
            pixels[dst_base + 3] = 1.0;
        }
    }

    FloatImage {
        pixels: pixels.into(),
        width,
        height,
    }
}

fn decoder_color_type_label(color_type: image::ColorType) -> &'static str {
    use image::ColorType::*;
    match color_type {
        L8 | La8 | Rgb8 | Rgba8 => "8-bit",
        L16 | La16 | Rgb16 | Rgba16 => "16-bit",
        Rgb32F | Rgba32F => "32-bit float",
        _ => "Unknown",
    }
}

fn working_space_image(image: FloatImage, color_space: &ColorSpace) -> FloatImage {
    let mut pixels = image.pixels.to_vec();
    to_acescct_f32(&mut pixels, color_space);
    FloatImage {
        pixels: pixels.into(),
        width: image.width,
        height: image.height,
    }
}

// ── ICC profile detection ─────────────────────────────────────────────────────

fn detect_jpeg_colorspace(bytes: &[u8]) -> ColorSpace {
    let icc = extract_jpeg_icc(bytes);
    icc.as_deref()
        .map(identify_icc_profile)
        .unwrap_or(ColorSpace::Srgb)
}

fn extract_jpeg_icc(bytes: &[u8]) -> Option<Vec<u8>> {
    const ICC_SIG: &[u8] = b"ICC_PROFILE\0";
    let mut i = 2;
    while i + 4 < bytes.len() {
        if bytes[i] != 0xFF {
            break;
        }
        let marker = bytes[i + 1];
        let seg_len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if marker == 0xE2 && i + 4 + ICC_SIG.len() < bytes.len() {
            let payload = &bytes[i + 4..i + 2 + seg_len];
            if payload.starts_with(ICC_SIG) {
                let profile_data = payload[ICC_SIG.len() + 2..].to_vec();
                return Some(profile_data);
            }
        }
        i += 2 + seg_len;
    }
    None
}

fn detect_png_colorspace(bytes: &[u8]) -> ColorSpace {
    if bytes.len() < 8 {
        return ColorSpace::Unknown;
    }
    let mut i = 8;
    while i + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])
            as usize;
        let chunk_type = &bytes[i + 4..i + 8];
        match chunk_type {
            b"sRGB" => return ColorSpace::Srgb,
            b"iCCP" => {
                let data = &bytes[i + 8..i + 8 + len];
                if let Some(null_pos) = data.iter().position(|&b| b == 0) {
                    let profile_name =
                        std::str::from_utf8(&data[..null_pos]).unwrap_or("");
                    return identify_icc_by_name(profile_name);
                }
                return ColorSpace::Unknown;
            }
            b"gAMA" => return ColorSpace::Srgb,
            b"IDAT" => break,
            _ => {}
        }
        i += 12 + len;
    }
    ColorSpace::Unknown
}

fn identify_icc_profile(icc: &[u8]) -> ColorSpace {
    if icc.len() < 20 {
        return ColorSpace::Unknown;
    }
    let cs_sig = &icc[16..20];
    let ascii: String = icc
        .iter()
        .filter(|&&b| b != 0)
        .map(|&b| b as char)
        .collect();
    if ascii.contains("Adobe RGB") || ascii.contains("AdobeRGB") {
        return ColorSpace::AdobeRgb;
    }
    if ascii.contains("Display P3") || ascii.contains("P3 D65") {
        return ColorSpace::DisplayP3;
    }
    if ascii.contains("ProPhoto") || ascii.contains("ROMM") {
        return ColorSpace::ProPhotoRgb;
    }
    if ascii.contains("sRGB") || cs_sig == b"RGB " {
        return ColorSpace::Srgb;
    }
    ColorSpace::Srgb
}

fn identify_icc_by_name(name: &str) -> ColorSpace {
    let n = name.to_lowercase();
    if n.contains("adobe") {
        ColorSpace::AdobeRgb
    } else if n.contains("p3") {
        ColorSpace::DisplayP3
    } else if n.contains("prophoto") || n.contains("romm") {
        ColorSpace::ProPhotoRgb
    } else if n.contains("srgb") {
        ColorSpace::Srgb
    } else {
        ColorSpace::Unknown
    }
}
