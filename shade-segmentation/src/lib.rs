//! Interactive subject picking with SAM2.1 (hiera-tiny, Apache-2.0).
//!
//! [`SubjectPicker::encode`] runs the vision encoder once per image and
//! returns an embedding; [`SubjectPicker::pick`] turns a set of positive and
//! negative clicks into a soft R8 mask in milliseconds. The decoder takes the
//! clicks as one prompt set, so each extra click refines the previous answer.
//!
//! Model files are not vendored: see `scripts/fetch-subject-model.sh`.

use anyhow::{anyhow, Context, Result};
use image::imageops::FilterType;
use ort::{
    memory::Allocator,
    session::{Session, SessionInputValue},
    value::Tensor,
};
use std::path::Path;

/// Side of the square input the image processor feeds the encoder.
pub const IMAGE_SIZE: u32 = 1024;
const EMBEDDING_NAMES: [&str; 3] = [
    "image_embeddings.0",
    "image_embeddings.1",
    "image_embeddings.2",
];
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
const THREADS: usize = 8;

/// A click in image-normalized coordinates (0..1 across the encoded frame).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickPoint {
    pub x: f32,
    pub y: f32,
    /// `false` removes the clicked area from the mask.
    pub positive: bool,
}

pub struct Embedding {
    tensors: Vec<(String, Vec<i64>, Vec<f32>)>,
}

pub struct SubjectPicker {
    encoder: Session,
    decoder: Session,
}

impl SubjectPicker {
    pub fn load(encoder_file: &Path, decoder_file: &Path) -> Result<Self> {
        let encoder = Session::builder()?
            .with_intra_threads(THREADS)
            .map_err(|error| anyhow!("failed to configure subject encoder: {error}"))?
            .commit_from_file(encoder_file)
            .with_context(|| {
                format!("failed to open subject encoder: {}", encoder_file.display())
            })?;
        let decoder = Session::builder()?
            .with_intra_threads(THREADS)
            .map_err(|error| anyhow!("failed to configure subject decoder: {error}"))?
            .commit_from_file(decoder_file)
            .with_context(|| {
                format!("failed to open subject decoder: {}", decoder_file.display())
            })?;
        for name in EMBEDDING_NAMES {
            if !encoder.outputs().iter().any(|out| out.name() == name) {
                return Err(anyhow!("subject encoder is missing output {name}"));
            }
            if !decoder.inputs().iter().any(|input| input.name() == name) {
                return Err(anyhow!("subject decoder is missing input {name}"));
            }
        }
        Ok(Self { encoder, decoder })
    }

    /// Encode `rgba` (tightly packed, `width`×`height`) for later picks.
    pub fn encode(&mut self, rgba: &[u8], width: u32, height: u32) -> Result<Embedding> {
        let expected = (width as usize) * (height as usize) * 4;
        if rgba.len() != expected {
            return Err(anyhow!(
                "subject input is {} bytes, expected {expected} for {width}x{height}",
                rgba.len()
            ));
        }
        let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())
            .ok_or_else(|| anyhow!("subject input does not match {width}x{height}"))?;
        let resized =
            image::imageops::resize(&image, IMAGE_SIZE, IMAGE_SIZE, FilterType::Triangle);
        let side = IMAGE_SIZE as usize;
        let mut pixels = vec![0.0_f32; 3 * side * side];
        for (x, y, pixel) in resized.enumerate_pixels() {
            let index = (y as usize) * side + x as usize;
            for channel in 0..3 {
                let value = f32::from(pixel[channel]) / 255.0;
                pixels[channel * side * side + index] =
                    (value - MEAN[channel]) / STD[channel];
            }
        }
        let input = Tensor::from_array((
            vec![1_i64, 3, IMAGE_SIZE as i64, IMAGE_SIZE as i64],
            pixels,
        ))?;
        let outputs = self
            .encoder
            .run(vec![(
                "pixel_values".to_string(),
                SessionInputValue::from(input),
            )])
            .context("subject encoder failed")?;
        let mut tensors = Vec::with_capacity(EMBEDDING_NAMES.len());
        for name in EMBEDDING_NAMES {
            let (shape, data) = outputs[name]
                .try_extract_tensor::<f32>()
                .with_context(|| format!("subject encoder output {name} is missing"))?;
            tensors.push((
                name.to_string(),
                shape.iter().copied().collect(),
                data.to_vec(),
            ));
        }
        Ok(Embedding { tensors })
    }

    /// Mask the object under `points`, at `out_width`×`out_height`.
    pub fn pick(
        &mut self,
        embedding: &Embedding,
        points: &[PickPoint],
        out_width: u32,
        out_height: u32,
    ) -> Result<Vec<u8>> {
        if points.is_empty() {
            return Err(anyhow!("subject picking needs at least one click"));
        }
        let coordinates = points
            .iter()
            .flat_map(|point| {
                [
                    (point.x.clamp(0.0, 1.0) * IMAGE_SIZE as f32)
                        .min(IMAGE_SIZE as f32 - 1.0),
                    (point.y.clamp(0.0, 1.0) * IMAGE_SIZE as f32)
                        .min(IMAGE_SIZE as f32 - 1.0),
                ]
            })
            .collect::<Vec<_>>();
        let labels = points
            .iter()
            .map(|point| i64::from(point.positive))
            .collect::<Vec<_>>();
        let count = points.len() as i64;
        let input_points = Tensor::from_array((vec![1_i64, 1, count, 2], coordinates))?;
        let input_labels = Tensor::from_array((vec![1_i64, 1, count], labels))?;
        // The decoder requires a box tensor; an empty one keeps the clicks as
        // their own prompt set. A zero-area box would join them and bias the
        // mask towards the corner.
        let input_boxes = Tensor::<f32>::new(&Allocator::default(), [1_usize, 0, 4])?;

        let mut inputs: Vec<(String, SessionInputValue)> = vec![
            ("input_points".to_string(), input_points.into()),
            ("input_labels".to_string(), input_labels.into()),
            ("input_boxes".to_string(), input_boxes.into()),
        ];
        for (name, shape, data) in &embedding.tensors {
            inputs.push((
                name.clone(),
                Tensor::from_array((shape.clone(), data.clone()))?.into(),
            ));
        }
        let outputs = self.decoder.run(inputs).context("subject decoder failed")?;

        let (score_shape, scores) = outputs["iou_scores"]
            .try_extract_tensor::<f32>()
            .context("subject decoder output iou_scores is missing")?;
        let (mask_shape, masks) = outputs["pred_masks"]
            .try_extract_tensor::<f32>()
            .context("subject decoder output pred_masks is missing")?;
        let score_dims = score_shape.iter().copied().collect::<Vec<_>>();
        let mask_dims = mask_shape.iter().copied().collect::<Vec<_>>();
        if score_dims.len() != 3 || mask_dims.len() != 5 {
            return Err(anyhow!(
                "subject decoder returned unexpected shapes {score_dims:?} and {mask_dims:?}"
            ));
        }
        let choices = score_dims[2] as usize;
        if choices == 0 {
            return Err(anyhow!("subject decoder returned no mask choices"));
        }
        // One prompt set per image: `[batch=1, prompts=1, choices, h, w]`.
        let (mask_height, mask_width) = (mask_dims[3] as usize, mask_dims[4] as usize);
        if mask_width == 0 || mask_height == 0 {
            return Err(anyhow!("subject decoder returned an empty mask"));
        }
        let best = (0..choices)
            .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
            .expect("choices > 0");
        let offset = best * mask_width * mask_height;
        let mask = &masks[offset..offset + mask_width * mask_height];

        // SAM masks are a threshold at logit 0 on the *upsampled logits*. The
        // raw sigmoid varies per embedding patch inside the object, which
        // shows as a grid of squares once an adjustment is applied through it.
        // `image`'s resize clamps f32 samples to 0..1, which would erase the
        // sign of the logits, so they are sampled bilinearly here (pixel
        // centres, like SAM's `interpolate(align_corners=False)`).
        let (out_width, out_height) =
            (out_width.max(1) as usize, out_height.max(1) as usize);
        let axis = |out: usize, size: usize| -> Vec<(usize, usize, f32)> {
            let scale = size as f32 / out as f32;
            (0..out)
                .map(|i| {
                    let pos =
                        ((i as f32 + 0.5) * scale - 0.5).clamp(0.0, (size - 1) as f32);
                    let lo = pos.floor() as usize;
                    (lo, (lo + 1).min(size - 1), pos - lo as f32)
                })
                .collect()
        };
        let columns = axis(out_width, mask_width);
        let rows = axis(out_height, mask_height);
        let mut alpha = Vec::with_capacity(out_width * out_height);
        for &(y0, y1, fy) in &rows {
            let top = &mask[y0 * mask_width..(y0 + 1) * mask_width];
            let bottom = &mask[y1 * mask_width..(y1 + 1) * mask_width];
            for &(x0, x1, fx) in &columns {
                let upper = top[x0] + (top[x1] - top[x0]) * fx;
                let lower = bottom[x0] + (bottom[x1] - bottom[x0]) * fx;
                alpha.push(logit_to_alpha(upper + (lower - upper) * fy));
            }
        }
        Ok(alpha)
    }
}

/// Logit half-width of the antialiased edge: everything beyond it is fully
/// in or out, so only the boundary is soft.
const EDGE_LOGIT: f32 = 1.0;

fn logit_to_alpha(logit: f32) -> u8 {
    let t = (logit / (2.0 * EDGE_LOGIT) + 0.5).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    (smooth * 255.0).round() as u8
}
