#![allow(deprecated)]

use shade_lib::{
    AdjustmentOp, ColorParams, ColorSpace, FloatImage, HslParams, LayerStack, MaskData,
    PixelRect, PreviewCrop, PreviewQuality, PreviewViewport, Renderer, TextureId,
};
use std::collections::HashMap;
use std::hint::black_box;
use std::time::{Duration, Instant};

const WIDTH: u32 = 2560;
const HEIGHT: u32 = 1600;
const TEXTURE_ID: TextureId = 1;
const WARMUP: u32 = 3;
const ITERATIONS: u32 = 30;

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    run(&runtime)
}

fn run(rt: &tokio::runtime::Runtime) -> anyhow::Result<()> {
    let renderer = rt.block_on(Renderer::new())?;
    let image = make_image(WIDTH, HEIGHT);
    let rgba8: Vec<u8> = image
        .pixels
        .iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
        .collect();
    let sources = HashMap::from([(TEXTURE_ID, image.clone())]);
    renderer.set_preview_source(TEXTURE_ID, &image);
    let viewport = PreviewViewport {
        region: PreviewCrop {
            x: 0.0,
            y: 0.0,
            width: WIDTH as f32,
            height: HEIGHT as f32,
        },
        width: WIDTH,
        height: HEIGHT,
    };

    let stack = slider_stack(1.0);
    let old = rt
        .block_on(renderer.render_stack_preview(
            &stack, &sources, WIDTH, HEIGHT, WIDTH, HEIGHT, None,
        ))?;
    let new = rt.block_on(renderer.render_preview(
        &stack,
        WIDTH,
        HEIGHT,
        &viewport,
        &ColorSpace::Srgb,
        PreviewQuality::Final,
        None,
    ))?;
    let max_diff = old
        .chunks_exact(4)
        .zip(new.bgra.chunks_exact(4))
        .flat_map(|(rgba, bgra)| {
            [
                (rgba[0], bgra[2]),
                (rgba[1], bgra[1]),
                (rgba[2], bgra[0]),
                (rgba[3], bgra[3]),
            ]
        })
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .expect("non-empty frame");
    assert!(
        max_diff <= 1,
        "GPU encode differs from CPU preview by {max_diff}"
    );
    println!("{{\"phase\":\"color_parity\",\"max_channel_diff\":{max_diff}}}");

    let mut checksum = 0usize;
    bench("old_render_with_ops", |i| {
        let ops = slider_ops(i as f32);
        let pixels = rt
            .block_on(renderer.render_with_ops(&rgba8, WIDTH, HEIGHT, &ops))
            .unwrap();
        checksum ^= black_box(pixels[i as usize % pixels.len()] as usize);
    });
    bench("old_render_stack_preview", |i| {
        let stack = slider_stack(i as f32);
        let pixels = rt
            .block_on(renderer.render_stack_preview(
                &stack, &sources, WIDTH, HEIGHT, WIDTH, HEIGHT, None,
            ))
            .unwrap();
        checksum ^= black_box(pixels[i as usize % pixels.len()] as usize);
    });
    bench("new_render_preview_full", |i| {
        let stack = slider_stack(i as f32);
        let frame = rt
            .block_on(renderer.render_preview(
                &stack,
                WIDTH,
                HEIGHT,
                &viewport,
                &ColorSpace::Srgb,
                PreviewQuality::Interactive,
                None,
            ))
            .unwrap();
        checksum ^= black_box(frame.bgra[i as usize % frame.bgra.len()] as usize);
    });
    let mut stack = slider_stack(0.0);
    let masked = stack.add_adjustment_layer(vec![tone(0.8, 0.1)]);
    stack.set_mask(masked, MaskData::new_empty(WIDTH, HEIGHT));
    bench("new_render_preview_brush_tile", |i| {
        let (x, y) = (300 + i * 40, 400 + i * 10);
        paint_dab(&mut stack, x, y);
        let frame = rt
            .block_on(renderer.render_preview(
                &stack,
                WIDTH,
                HEIGHT,
                &viewport,
                &ColorSpace::Srgb,
                PreviewQuality::Interactive,
                Some(PixelRect {
                    x: x - 32,
                    y: y - 32,
                    width: 64,
                    height: 64,
                }),
            ))
            .unwrap();
        checksum ^= black_box(frame.bgra[i as usize % frame.bgra.len()] as usize);
    });
    bench("new_render_preview_brush_full_readback", |i| {
        let (x, y) = (300 + i * 40, 400 + i * 10);
        paint_dab(&mut stack, x, y);
        let frame = rt
            .block_on(renderer.render_preview(
                &stack,
                WIDTH,
                HEIGHT,
                &viewport,
                &ColorSpace::Srgb,
                PreviewQuality::Interactive,
                None,
            ))
            .unwrap();
        checksum ^= black_box(frame.bgra[i as usize % frame.bgra.len()] as usize);
    });
    // A masked layer whose mask is unchanged between frames (slider drag on
    // a masked layer): the mask texture is reused instead of re-uploaded.
    bench("new_render_preview_masked_unchanged", |i| {
        let frame = rt
            .block_on(renderer.render_preview(
                &stack,
                WIDTH,
                HEIGHT,
                &viewport,
                &ColorSpace::Srgb,
                PreviewQuality::Interactive,
                None,
            ))
            .unwrap();
        checksum ^= black_box(frame.bgra[i as usize % frame.bgra.len()] as usize);
    });
    println!("{{\"checksum\":{checksum}}}");
    Ok(())
}

fn bench(phase: &str, mut frame: impl FnMut(u32)) {
    for i in 0..WARMUP {
        frame(i);
    }
    let mut samples: Vec<Duration> = (WARMUP..WARMUP + ITERATIONS)
        .map(|i| {
            let t = Instant::now();
            frame(i);
            t.elapsed()
        })
        .collect();
    samples.sort();
    let mean = samples.iter().sum::<Duration>() / ITERATIONS;
    println!(
        "{{\"phase\":\"{phase}\",\"width\":{WIDTH},\"height\":{HEIGHT},\"mean_ms\":{:.2},\"median_ms\":{:.2},\"min_ms\":{:.2}}}",
        mean.as_secs_f64() * 1e3,
        samples[samples.len() / 2].as_secs_f64() * 1e3,
        samples[0].as_secs_f64() * 1e3,
    );
}

fn paint_dab(stack: &mut LayerStack, cx: u32, cy: u32) {
    let mask = stack.masks.values_mut().next().expect("mask");
    let mut pixels = mask.pixels.to_vec();
    for y in cy - 24..cy + 24 {
        for x in cx - 24..cx + 24 {
            pixels[(y * WIDTH + x) as usize] = 255;
        }
    }
    mask.pixels = pixels.into();
}

fn slider_ops(step: f32) -> Vec<AdjustmentOp> {
    vec![
        tone((step * 0.23).sin() * 1.2, (step * 0.17).cos() * 0.25),
        AdjustmentOp::Color(ColorParams {
            saturation: 1.0 + (step * 0.11).sin() * 0.25,
            vibrancy: 0.22,
            temperature: (step * 0.07).cos() * 0.18,
            tint: 0.0,
        }),
        AdjustmentOp::Hsl(HslParams {
            red_sat: 0.08,
            green_lum: -0.03,
            blue_hue: 0.04,
            ..HslParams::default()
        }),
    ]
}

fn slider_stack(step: f32) -> LayerStack {
    let mut stack = LayerStack::new();
    stack.add_image_layer(TEXTURE_ID, WIDTH, HEIGHT);
    stack.add_adjustment_layer(slider_ops(step));
    stack
}

fn tone(exposure: f32, contrast: f32) -> AdjustmentOp {
    AdjustmentOp::Tone {
        exposure,
        contrast,
        blacks: -0.02,
        whites: 0.03,
        highlights: -0.08,
        shadows: 0.05,
        gamma: 1.0,
    }
}

fn make_image(width: u32, height: u32) -> FloatImage {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let fx = x as f32 / width as f32;
            let fy = y as f32 / height as f32;
            let wave = ((x.wrapping_mul(13) ^ y.wrapping_mul(31)) & 255) as f32 / 255.0;
            pixels.push(0.2 + fx * 0.45 + wave * 0.04);
            pixels.push(0.2 + fy * 0.4 + wave * 0.03);
            pixels.push(0.25 + (1.0 - fx) * 0.3 + wave * 0.02);
            pixels.push(1.0);
        }
    }
    FloatImage {
        pixels: pixels.into(),
        width,
        height,
    }
}
