//! AI / JSON-driven non-destructive editing with `libshade`.
//!
//! Demonstrates deserializing structured `Edit` commands (for example, generated
//! by an LLM tool call or automation pipeline), applying them to a `Document`,
//! and rendering the result on the GPU.
//!
//! ```sh
//! cargo run -p libshade --example ai_json_edit -- input.jpg output.png
//! ```

use anyhow::{Context, Result};
use libshade::document::{Document, Edit};
use libshade::{FloatImage, RenderRequest, Renderer, TextureId};
use std::collections::HashMap;
use std::path::PathBuf;

const BASE: TextureId = 1;

/// Example sequence of typed `Edit` commands in JSON — the exact format an AI
/// agent or remote client can produce to grade an image non-destructively.
const AI_EDITS_JSON: &str = r#"[
  {
    "AddAdjustmentLayer": {
      "ops": [
        {
          "Tone": {
            "exposure": 0.35,
            "contrast": 0.2,
            "blacks": -0.02,
            "whites": 0.02,
            "highlights": 0.25,
            "shadows": 0.15,
            "gamma": 1.0
          }
        },
        {
          "Color": {
            "saturation": 1.15,
            "vibrancy": 0.15,
            "temperature": 0.12,
            "tint": 0.0,
            "lift": { "x": 0.0, "y": 0.0, "exposure": 0.0, "saturation": 1.0 },
            "gamma": { "x": 0.0, "y": 0.0, "exposure": 0.0, "saturation": 1.0 },
            "gain": { "x": 0.0, "y": 0.0, "exposure": 0.0, "saturation": 1.0 }
          }
        },
        {
          "Vignette": {
            "amount": 0.3,
            "midpoint": 0.5,
            "feather": 0.3,
            "roundness": 1.0
          }
        }
      ]
    }
  }
]"#;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        anyhow::bail!("usage: ai_json_edit <input image> <output.png>");
    };

    let (image, _info) = shade_io::load_image_f32_with_info(&input)?;
    let (width, height) = (image.width, image.height);
    let sources: HashMap<TextureId, FloatImage> = HashMap::from([(BASE, image)]);

    let edits: Vec<Edit> =
        serde_json::from_str(AI_EDITS_JSON).context("invalid JSON edit list")?;
    let mut doc = Document::with_base_image(BASE, width, height);
    for edit in edits {
        doc.apply(edit)?;
    }

    let renderer = Renderer::new().await?;
    let rendered = renderer
        .render(doc.stack(), &sources, &RenderRequest::full(width, height))
        .await?;
    image::save_buffer(&output, &rendered.pixels, width, height, image::ColorType::Rgba8)?;

    println!(
        "applied AI JSON edits -> {} ({width}x{height})",
        output.display()
    );
    Ok(())
}
