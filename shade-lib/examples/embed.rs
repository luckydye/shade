//! Embedding shade-lib: decode an image, edit it as a `Document`, render it,
//! and save the edits so they load again.
//!
//! ```sh
//! cargo run -p shade-lib --example embed -- input.jpg output.png
//! ```
//!
//! Writes `output.png` and the edits next to it as `output.json`.

use anyhow::{ensure, Context, Result};
use shade_lib::document::{Document, Edit, EditData, NewMask};
use shade_lib::{
    AdjustmentOp, ColorParams, FloatImage, RenderRequest, Renderer, TextureId, ToneParams,
};
use std::collections::HashMap;
use std::path::PathBuf;

/// The texture id the document refers to its picture by.
const BASE: TextureId = 1;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        anyhow::bail!("usage: embed <input image> <output.png>");
    };

    // Decode. shade-io converts to the ACEScct working space a `FloatImage`
    // holds; other decoders convert with `shade_lib::to_acescct_f32`.
    let (image, _info) = shade_io::load_image_f32_with_info(&input)?;
    let (width, height) = (image.width, image.height);
    let sources: HashMap<TextureId, FloatImage> = HashMap::from([(BASE, image)]);

    // Edit. Layers are addressed by stable `LayerId`s; `record` closes an
    // undo step (changes within a short interval merge into one).
    let mut doc = Document::with_base_image(BASE, width, height);
    let look = doc
        .apply(Edit::AddAdjustmentLayer {
            ops: vec![
                AdjustmentOp::Tone(ToneParams {
                    exposure: 0.4,
                    contrast: 0.15,
                    ..ToneParams::NEUTRAL
                }),
                AdjustmentOp::Color(ColorParams {
                    saturation: 1.2,
                    ..ColorParams::NEUTRAL
                }),
            ],
        })?
        .context("adding a layer returns its id")?;
    doc.apply(Edit::SetMask {
        layer: look,
        mask: NewMask::Radial {
            cx: width as f32 / 2.0,
            cy: height as f32 / 2.0,
            radius: width.min(height) as f32 / 2.0,
        },
    })?;
    doc.record(0.0);
    doc.apply(Edit::SetLayerOpacity {
        layer: look,
        opacity: 0.2,
    })?;
    doc.record(10_000.0);
    ensure!(doc.undo(), "the opacity change undoes");

    // Render the whole canvas as sRGB RGBA8.
    let renderer = Renderer::new().await?;
    let request = RenderRequest::full(width, height);
    let rendered = renderer.render(doc.stack(), &sources, &request).await?;
    image::save_buffer(&output, &rendered.pixels, width, height, image::ColorType::Rgba8)?;

    // Save the edits. The picture is not part of them: it reloads from its
    // own source under the same texture id.
    let edits_path = output.with_extension("json");
    std::fs::write(&edits_path, serde_json::to_string_pretty(&doc.edit_data())?)?;

    // Load them onto the picture again: the same pixels.
    let edits: EditData = serde_json::from_str(&std::fs::read_to_string(&edits_path)?)?;
    let mut reloaded = Document::with_base_image(BASE, width, height);
    let lost_masks = reloaded.replace_edits(edits)?;
    ensure!(lost_masks.is_empty(), "every mask is rebuilt");
    let again = renderer.render(reloaded.stack(), &sources, &request).await?;
    ensure!(again.pixels == rendered.pixels, "reloaded edits render the same");

    println!("wrote {} and {}", output.display(), edits_path.display());
    Ok(())
}
