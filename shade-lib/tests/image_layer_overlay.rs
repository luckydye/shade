//! An added image layer (smaller than the canvas) composites where its
//! transform places it, and an adjustment above it applies to everything
//! below: the added image and the base image around it.

use shade_lib::{AdjustmentOp, AffineTransform, FloatImage, LayerStack, Renderer, TextureId};
use std::collections::HashMap;

const SIZE: u32 = 64;
const OVERLAY: u32 = 32;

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

fn flat(size: u32, value: f32) -> FloatImage {
    let mut pixels = vec![value; (size * size * 4) as usize];
    for alpha in pixels.iter_mut().skip(3).step_by(4) {
        *alpha = 1.0;
    }
    FloatImage {
        pixels: pixels.into(),
        width: size,
        height: size,
    }
}

fn red(pixels: &[u8], x: u32, y: u32) -> i32 {
    i32::from(pixels[((y * SIZE + x) * 4) as usize])
}

async fn renderer() -> Option<Renderer> {
    match Renderer::new().await {
        Ok(renderer) => Some(renderer),
        Err(error) if error.to_string().contains("No suitable wgpu adapter found") => {
            eprintln!("SKIP: {error}");
            None
        }
        Err(error) => panic!("renderer init failed: {error}"),
    }
}

/// Base image, then the 32px overlay in the top-left quarter.
fn base_and_overlay() -> (LayerStack, HashMap<TextureId, FloatImage>) {
    let (base, overlay): (TextureId, TextureId) = (1, 2);
    let mut stack = LayerStack::new();
    stack.add_image_layer(base, SIZE, SIZE);
    stack.add_asset_image_layer(overlay, "asset".into(), AffineTransform::identity(), None);
    let sources = HashMap::from([(base, flat(SIZE, 0.3)), (overlay, flat(OVERLAY, 0.4))]);
    (stack, sources)
}

/// Wrap the layers from `first` up in one group, header on top.
fn group_from(stack: &mut LayerStack, first: usize) {
    for entry in &mut stack.layers[first..] {
        entry.grouped = true;
    }
    stack.layers.push(shade_lib::LayerEntry {
        layer: shade_lib::Layer::Group { collapsed: false },
        name: None,
        precision: shade_lib::LayerPrecision::Half,
        blend_mode: shade_lib::BlendMode::Normal,
        opacity: 1.0,
        mask: None,
        mask_inverted: false,
        visible: true,
        grouped: false,
    });
}

async fn render(
    renderer: &Renderer,
    stack: &LayerStack,
    sources: &HashMap<TextureId, FloatImage>,
) -> Vec<u8> {
    renderer
        .render_stack_preview(stack, sources, SIZE, SIZE, SIZE, SIZE, None)
        .await
        .expect("render image layers")
}

const INSIDE: (u32, u32) = (8, 8);
const OUTSIDE: (u32, u32) = (SIZE - 8, SIZE - 8);

#[tokio::test]
async fn adjustment_in_a_group_with_an_image_adjusts_only_that_image() {
    let Some(renderer) = renderer().await else {
        return;
    };
    let (mut stack, sources) = base_and_overlay();
    let plain = render(&renderer, &stack, &sources).await;
    stack.add_adjustment_layer(vec![tone(1.0)]);
    group_from(&mut stack, 1);
    let grouped = render(&renderer, &stack, &sources).await;
    assert!(
        red(&grouped, INSIDE.0, INSIDE.1) > red(&plain, INSIDE.0, INSIDE.1) + 10,
        "the group's image is brightened"
    );
    assert!(
        (red(&grouped, OUTSIDE.0, OUTSIDE.1) - red(&plain, OUTSIDE.0, OUTSIDE.1)).abs() <= 1,
        "the base image outside the group is untouched"
    );
}

#[tokio::test]
async fn a_group_of_only_adjustments_still_adjusts_everything_below() {
    let Some(renderer) = renderer().await else {
        return;
    };
    let (mut stack, sources) = base_and_overlay();
    let plain = render(&renderer, &stack, &sources).await;
    let adjustment = stack.add_adjustment_layer(vec![tone(1.0)]);
    group_from(&mut stack, adjustment);
    let grouped = render(&renderer, &stack, &sources).await;
    for (x, y) in [INSIDE, OUTSIDE] {
        assert!(
            red(&grouped, x, y) > red(&plain, x, y) + 10,
            "the adjustment-only group brightens ({x}, {y})"
        );
    }
}

#[tokio::test]
async fn adjustment_above_an_added_image_applies_to_both_images() {
    let Some(renderer) = renderer().await else {
        return;
    };
    let (base, overlay): (TextureId, TextureId) = (1, 2);
    let mut stack = LayerStack::new();
    stack.add_image_layer(base, SIZE, SIZE);
    // Identity transform: the 32px overlay covers the canvas' top-left quarter.
    stack.add_asset_image_layer(
        overlay,
        "asset".into(),
        AffineTransform::identity(),
        None,
    );
    // ACEScct values: both mid-dark, so brightening never clips.
    let sources = HashMap::from([(base, flat(SIZE, 0.3)), (overlay, flat(OVERLAY, 0.4))]);
    let render = |stack: LayerStack| {
        let sources = sources.clone();
        let renderer = &renderer;
        async move {
            renderer
                .render_stack_preview(&stack, &sources, SIZE, SIZE, SIZE, SIZE, None)
                .await
                .expect("render image layers")
        }
    };

    let plain = render(stack.clone()).await;
    let (inside, outside) = ((8, 8), (SIZE - 8, SIZE - 8));
    assert!(
        red(&plain, inside.0, inside.1) > red(&plain, outside.0, outside.1) + 20,
        "the brighter overlay shows in the top-left quarter only"
    );

    stack.add_adjustment_layer(vec![tone(1.0)]);
    let adjusted = render(stack).await;
    for (x, y) in [inside, outside] {
        assert!(
            red(&adjusted, x, y) > red(&plain, x, y) + 10,
            "the adjustment brightens ({x}, {y}): {} -> {}",
            red(&plain, x, y),
            red(&adjusted, x, y)
        );
    }
}
