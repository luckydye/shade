//! Bring your own `wgpu` device with `Renderer::with_device` and
//! `Renderer::render_to_texture`.
//!
//! Use this pattern when embedding `libshade` into an existing `wgpu` host
//! (`winit`, `egui`, `iced`, `bevy`, `gpui`, etc.) so rendered frames stay on
//! the GPU without CPU readback.
//!
//! ```sh
//! cargo run -p libshade --example wgpu_device
//! ```

use anyhow::{Context, Result};
use libshade::document::{Document, Edit};
use libshade::wgpu;
use libshade::{AdjustmentOp, FloatImage, RenderRequest, Renderer, TextureId, ToneParams};
use std::collections::HashMap;
use std::sync::Arc;

const BASE: TextureId = 1;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    // 1. Host creates its own wgpu adapter, device, and queue.
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .context("no compatible GPU adapter found")?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            ..Default::default()
        })
        .await?;
    let device = Arc::new(device);
    let queue = Arc::new(queue);

    // 2. Attach libshade's Renderer to the host's device.
    let renderer = Renderer::with_device(&adapter, Arc::clone(&device), Arc::clone(&queue));

    // 3. Build a synthetic 256x256 image and apply a non-destructive edit.
    let (width, height) = (256, 256);
    let rgba8 = vec![128u8; (width * height * 4) as usize];
    let image = FloatImage::from_srgb8_rgba(width, height, &rgba8)?;
    let sources = HashMap::from([(BASE, image)]);

    let mut doc = Document::with_base_image(BASE, width, height);
    doc.apply(Edit::AddAdjustmentLayer {
        ops: vec![AdjustmentOp::Tone(ToneParams {
            exposure: 0.5,
            ..ToneParams::NEUTRAL
        })],
    })?;

    // 4. Render directly to a linear premultiplied Rgba16Float GPU texture.
    let texture = renderer.render_to_texture(
        doc.stack(),
        &sources,
        &RenderRequest::full(width, height),
    )?;
    println!(
        "rendered GPU texture ({}x{}, {:?})",
        texture.width(),
        texture.height(),
        texture.format()
    );
    Ok(())
}
