//! A layer mask limits where its adjustment applies; inverting it flips the
//! applied region. Exercises the composite shader's mask flags end to end.

use shade_lib::{
    AdjustmentOp, FloatImage, LayerStack, MaskData, MaskParams, Renderer, TextureId,
};
use std::collections::HashMap;
use std::sync::Arc;

const SIZE: u32 = 64;

fn tone(exposure: f32) -> AdjustmentOp {
    AdjustmentOp::Tone {
        exposure,
        contrast: 0.0,
        blacks: 0.0,
        whites: 0.0,
        highlights: 0.0,
        shadows: 0.0,
        gamma: 1.0,
    }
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

    let mut stack = LayerStack::new();
    let texture: TextureId = 1;
    stack.add_image_layer(texture, SIZE, SIZE);
    let adjustment = stack.add_adjustment_layer(vec![tone(4.0)]);

    let mut mask = MaskData::new_empty(SIZE, SIZE);
    for y in 0..SIZE {
        for x in 0..SIZE / 2 {
            Arc::make_mut(&mut mask.pixels)[(y * SIZE + x) as usize] = 255;
        }
    }
    stack.set_mask_with_params(
        adjustment,
        mask,
        MaskParams::Linear {
            x1: 0.0,
            y1: 0.0,
            x2: SIZE as f32 / 2.0,
            y2: 0.0,
        },
    );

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
                .render_stack_preview(&stack, &sources, SIZE, SIZE, SIZE, SIZE, None)
                .await
                .expect("render masked adjustment")
        }
    };

    // Left half masked in: only the left half is brightened.
    let pixels = render(&stack).await;
    assert!(
        red(&pixels, 8, SIZE / 2) > red(&pixels, SIZE - 8, SIZE / 2) + 10,
        "masked half is brighter before inversion"
    );

    stack.layers[adjustment].mask_inverted = true;
    let pixels = render(&stack).await;
    assert!(
        red(&pixels, SIZE - 8, SIZE / 2) > red(&pixels, 8, SIZE / 2) + 10,
        "inverted mask brightens the other half"
    );
}
