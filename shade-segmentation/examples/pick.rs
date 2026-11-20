//! Click through a SAM2 encoder/decoder pair and dump the mask.
//!
//! `cargo run -p shade-segmentation --example pick -- <encoder.onnx> <decoder.onnx> <image> <x:y:label>...`
//! where label 1 adds the area under the click and 0 removes it.

use shade_segmentation::{PickPoint, SubjectPicker};
use std::path::Path;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let (encoder, decoder, image_path) = (&args[0], &args[1], &args[2]);
    let clicks = args[3..]
        .iter()
        .map(|arg| {
            let parts = arg.split(':').collect::<Vec<_>>();
            Ok((
                parts[0].parse::<f32>()?,
                parts[1].parse::<f32>()?,
                parts[2] != "0",
            ))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    let image = image::open(image_path)?.into_rgba8();
    let (width, height) = image.dimensions();
    let points = clicks
        .iter()
        .map(|(x, y, positive)| PickPoint {
            x: x / width as f32,
            y: y / height as f32,
            positive: *positive,
        })
        .collect::<Vec<_>>();
    let start = Instant::now();
    let mut picker = SubjectPicker::load(Path::new(encoder), Path::new(decoder))?;
    let embedding = picker.encode(image.as_raw(), width, height)?;
    println!("encoder: {:?}", start.elapsed());
    let start = Instant::now();
    let mask = picker.pick(&embedding, &points, width, height)?;
    println!("decoder: {:?}", start.elapsed());
    let path = std::env::temp_dir().join("pick-mask.png");
    image::save_buffer(&path, &mask, width, height, image::ColorType::L8)?;
    println!("wrote {}", path.display());
    Ok(())
}
