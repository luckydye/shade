//! A layer mask limits where its adjustment applies; inverting it flips the
//! applied region. Exercises the composite shader's mask flags end to end.

use shade_lib::document::{Document, Edit, NewMask};
use shade_lib::{
    AdjustmentOp, FloatImage, LayerStack, RenderRequest, Renderer, TextureId, ToneParams,
};
use std::collections::HashMap;

const SIZE: u32 = 64;

fn tone(exposure: f32) -> AdjustmentOp {
    AdjustmentOp::Tone(ToneParams {
        exposure,
        ..ToneParams::NEUTRAL
    })
}

fn red(pixels: &[u8], x: u32, y: u32) -> u8 {
    pixels[((y * SIZE + x) * 4) as usize]
}

#[tokio::test]
async fn inverted_mask_flips_the_adjusted_region() {
    let renderer = match Renderer::new().await {
        Ok(renderer) => renderer,
        Err(error) if error.to_string().contains("No suitable wgpu adapter found") => {
            eprintln!("SKIP: {error}");
            return;
        }
        Err(error) => panic!("renderer init failed: {error}"),
    };

    let texture: TextureId = 1;
    let mut doc = Document::with_base_image(texture, SIZE, SIZE);
    let adjustment = doc
        .apply(Edit::AddAdjustmentLayer {
            ops: vec![tone(4.0)],
        })
        .unwrap()
        .expect("adding a layer returns its id");

    // The left half masked in.
    let pixels = (0..SIZE * SIZE)
        .map(|i| if i % SIZE < SIZE / 2 { 255 } else { 0 })
        .collect();
    doc.apply(Edit::SetMask {
        layer: adjustment,
        mask: NewMask::Subject { pixels },
    })
    .unwrap();

    let source = FloatImage {
        pixels: vec![0.5_f32; (SIZE * SIZE * 4) as usize].into(),
        width: SIZE,
        height: SIZE,
    };
    let sources = HashMap::from([(texture, source)]);
    let renderer = &renderer;
    let render = |stack: &LayerStack| {
        let sources = sources.clone();
        let stack = stack.clone();
        async move {
            renderer
                .render(&stack, &sources, &RenderRequest::full(SIZE, SIZE))
                .await
                .expect("render masked adjustment")
                .pixels
        }
    };

    // Left half masked in: only the left half is brightened.
    let pixels = render(doc.stack()).await;
    assert!(
        red(&pixels, 8, SIZE / 2) > red(&pixels, SIZE - 8, SIZE / 2) + 10,
        "masked half is brighter before inversion"
    );

    doc.apply(Edit::SetMaskInverted {
        layer: adjustment,
        inverted: true,
    })
    .unwrap();
    let pixels = render(doc.stack()).await;
    assert!(
        red(&pixels, SIZE - 8, SIZE / 2) > red(&pixels, 8, SIZE / 2) + 10,
        "inverted mask brightens the other half"
    );
}
