use anyhow::{anyhow, Result};
use shade_tagging::{photo_auto_tag_vocabulary, Siglip2Tagger, Siglip2TaggerConfig, TagImage};
use std::time::Instant;

/// Tags every image in a directory the way the desktop tagging worker does,
/// printing tags per image plus load and per-image timings.
fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 2 {
        return Err(anyhow!(
            "usage: cargo run -p shade-tagging --example siglip2_tag_dir -- <model_dir> <image_dir>"
        ));
    }
    let vocabulary = photo_auto_tag_vocabulary()?;
    let mut config = Siglip2TaggerConfig::base_patch16_224(&args[0]);
    config.acceptance_threshold = 0.03;
    let started = Instant::now();
    let mut tagger = Siglip2Tagger::new(config)?;
    println!("load_secs={:.3}", started.elapsed().as_secs_f64());
    let mut paths = std::fs::read_dir(&args[1])?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    let started = Instant::now();
    for path in &paths {
        let image = TagImage::from_dynamic_image(image::open(path)?);
        let result = tagger.tag_image_with_vocabulary(&image, &vocabulary)?;
        let tags = result
            .tags
            .iter()
            .map(|tag| format!("{}:{:.3}", tag.label, tag.score))
            .collect::<Vec<_>>();
        println!("{}\t{}", path.file_name().unwrap().to_string_lossy(), tags.join(","));
    }
    println!(
        "tag_secs={:.3} images={}",
        started.elapsed().as_secs_f64(),
        paths.len()
    );
    Ok(())
}
