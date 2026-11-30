//! A host that runs wgpu itself: the renderer works on the host's device and
//! hands over a texture holding what `render` reads back for the same request.

use shade_lib::document::{Document, Edit};
use shade_lib::wgpu;
use shade_lib::{
    AdjustmentOp, ColorMatrix3x3, FloatImage, OutputFormat, RenderRequest,
    Renderer, ToneParams,
};
use std::collections::HashMap;
use std::sync::Arc;

const WIDTH: u32 = 64;
const HEIGHT: u32 = 48;

/// The host's own adapter, device and queue.
async fn host_device() -> Option<(wgpu::Adapter, Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
    else {
        eprintln!("SKIP: no wgpu adapter");
        return None;
    };
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .expect("host device");
    Some((adapter, Arc::new(device), Arc::new(queue)))
}

/// A gradient in ACEScct whose right half is half transparent, so the
/// premultiplied output differs from straight alpha.
fn image() -> FloatImage {
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            pixels.push(0.3 + 0.2 * x as f32 / WIDTH as f32);
            pixels.push(0.35 + 0.1 * y as f32 / HEIGHT as f32);
            pixels.push(0.4);
            pixels.push(if x < WIDTH / 2 { 1.0 } else { 0.5 });
        }
    }
    FloatImage {
        pixels: pixels.into(),
        width: WIDTH,
        height: HEIGHT,
    }
}

/// Read `texture` back the way a host would.
fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<u8> {
    let bytes_per_row = WIDTH * 8;
    assert_eq!(bytes_per_row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("host readback"),
        size: u64::from(bytes_per_row * HEIGHT),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(HEIGHT),
            },
        },
        texture.size(),
    );
    queue.submit(Some(encoder.finish()));
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.expect("map host readback"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("wait for the host readback");
    let pixels = slice.get_mapped_range().expect("host readback is mapped").to_vec();
    pixels
}

#[tokio::test]
async fn render_to_texture_on_the_host_device_matches_render() {
    let Some((adapter, device, queue)) = host_device().await else {
        return;
    };
    let renderer = Renderer::with_device(&adapter, device.clone(), queue.clone());

    let mut doc = Document::with_base_image(1, WIDTH, HEIGHT);
    doc.apply(Edit::AddAdjustmentLayer {
        ops: vec![AdjustmentOp::Tone(ToneParams {
            exposure: 0.5,
            ..ToneParams::NEUTRAL
        })],
    })
    .unwrap();
    let stack = doc.stack();
    let sources = HashMap::from([(1, image())]);
    let request = RenderRequest {
        format: OutputFormat::RgbaF16Linear(ColorMatrix3x3::AP1_TO_DISPLAY_P3),
        ..RenderRequest::full(WIDTH, HEIGHT)
    };

    let texture = renderer
        .render_to_texture(stack, &sources, &request)
        .expect("render to texture");
    assert_eq!(texture.format(), wgpu::TextureFormat::Rgba16Float);
    assert_eq!((texture.width(), texture.height()), (WIDTH, HEIGHT));
    let from_texture = read_texture(&device, &queue, &texture);

    let rendered = renderer
        .render(stack, &sources, &request)
        .await
        .expect("render");
    assert_eq!(rendered.pixels.len(), (WIDTH * HEIGHT * 8) as usize);
    assert!(
        from_texture == rendered.pixels,
        "the texture holds different pixels than render reads back"
    );
}
