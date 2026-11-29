//! An added image layer (smaller than the canvas) composites where its
//! transform places it, and an adjustment above it applies to everything
//! below: the added image and the base image around it.

use shade_lib::document::{Document, Edit};
use shade_lib::{
    AdjustmentOp, AffineTransform, FloatImage, LayerId, LayerStack, RenderRequest, Renderer,
    TextureId, ToneParams,
};
use std::collections::HashMap;

const SIZE: u32 = 64;
const OVERLAY: u32 = 32;

fn tone(exposure: f32) -> AdjustmentOp {
    AdjustmentOp::Tone(ToneParams {
        exposure,
        ..ToneParams::NEUTRAL
    })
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

/// Base image, then the 32px overlay in the top-left quarter (identity
/// transform).
fn base_and_overlay() -> (Document, LayerId, HashMap<TextureId, FloatImage>) {
    let (base, overlay): (TextureId, TextureId) = (1, 2);
    let mut doc = Document::with_base_image(base, SIZE, SIZE);
    let layer = doc
        .apply(Edit::AddImageLayer {
            texture_id: overlay,
            asset: "asset".into(),
            width: OVERLAY,
            height: OVERLAY,
            name: None,
        })
        .unwrap()
        .expect("adding a layer returns its id");
    doc.apply(Edit::SetImageTransform {
        layer,
        transform: AffineTransform::identity(),
    })
    .unwrap();
    // ACEScct values: both mid-dark, so brightening never clips.
    let sources = HashMap::from([(base, flat(SIZE, 0.3)), (overlay, flat(OVERLAY, 0.4))]);
    (doc, layer, sources)
}

fn add_adjustment(doc: &mut Document) -> LayerId {
    doc.apply(Edit::AddAdjustmentLayer {
        ops: vec![tone(1.0)],
    })
    .unwrap()
    .expect("adding a layer returns its id")
}

async fn render(
    renderer: &Renderer,
    stack: &LayerStack,
    sources: &HashMap<TextureId, FloatImage>,
) -> Vec<u8> {
    renderer
        .render(stack, sources, &RenderRequest::full(SIZE, SIZE))
        .await
        .expect("render image layers")
        .pixels
}

const INSIDE: (u32, u32) = (8, 8);
const OUTSIDE: (u32, u32) = (SIZE - 8, SIZE - 8);

#[tokio::test]
async fn adjustment_in_a_group_with_an_image_adjusts_only_that_image() {
    let Some(renderer) = renderer().await else {
        return;
    };
    let (mut doc, overlay, sources) = base_and_overlay();
    let plain = render(&renderer, doc.stack(), &sources).await;
    let adjustment = add_adjustment(&mut doc);
    // Group the overlay, then step the adjustment down into the group.
    doc.apply(Edit::GroupLayer { layer: overlay }).unwrap();
    doc.apply(Edit::StepLayer {
        layer: adjustment,
        up: false,
    })
    .unwrap();
    assert!(doc.stack().layers().iter().filter(|entry| entry.grouped).count() == 2);
    let grouped = render(&renderer, doc.stack(), &sources).await;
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
    let (mut doc, _, sources) = base_and_overlay();
    let plain = render(&renderer, doc.stack(), &sources).await;
    let adjustment = add_adjustment(&mut doc);
    doc.apply(Edit::GroupLayer { layer: adjustment }).unwrap();
    let grouped = render(&renderer, doc.stack(), &sources).await;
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
    let (mut doc, _, sources) = base_and_overlay();
    let plain = render(&renderer, doc.stack(), &sources).await;
    let (inside, outside) = ((8, 8), (SIZE - 8, SIZE - 8));
    assert!(
        red(&plain, inside.0, inside.1) > red(&plain, outside.0, outside.1) + 20,
        "the brighter overlay shows in the top-left quarter only"
    );

    add_adjustment(&mut doc);
    let adjusted = render(&renderer, doc.stack(), &sources).await;
    for (x, y) in [inside, outside] {
        assert!(
            red(&adjusted, x, y) > red(&plain, x, y) + 10,
            "the adjustment brightens ({x}, {y}): {} -> {}",
            red(&plain, x, y),
            red(&adjusted, x, y)
        );
    }
}
