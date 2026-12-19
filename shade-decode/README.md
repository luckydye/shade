# libshade-decode

Lightweight image decoder and encoder for [`libshade`](https://crates.io/crates/libshade) — Camera RAW (CR2, CR3, NEF, ARW, RAF, ORF, RW2, DNG, …), OpenEXR, JPEG, PNG, TIFF, and WebP with EXIF orientation and ACEScct working-space conversion.

No GPU, database, networking, or async runtime dependencies. Disable the default `raw` feature (`default-features = false`) if you don't need camera RAW support.

## Quick start

```rust
use libshade::document::{Document, Edit};
use libshade::{AdjustmentOp, RenderRequest, Renderer, ToneParams};
use std::collections::HashMap;
use std::path::Path;

async fn process(input: &Path, output: &Path) -> anyhow::Result<()> {
    let (image, _info) = libshade_decode::decode_file(input)?;
    let (width, height) = (image.width, image.height);
    let sources = HashMap::from([(1, image)]);

    let mut doc = Document::with_base_image(1, width, height);
    doc.apply(Edit::AddAdjustmentLayer {
        ops: vec![AdjustmentOp::Tone(ToneParams {
            exposure: 0.4,
            ..ToneParams::NEUTRAL
        })],
    })?;

    let renderer = Renderer::new().await?;
    let rendered = renderer
        .render(doc.stack(), &sources, &RenderRequest::full(width, height))
        .await?;
    libshade_decode::save_png(output, &rendered.pixels, width, height)?;
    Ok(())
}
```

## License

Licensed under the [Apache License, Version 2.0](https://github.com/luckydye/shade/blob/main/LICENSE).
