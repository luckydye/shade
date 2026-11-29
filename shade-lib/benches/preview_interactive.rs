use shade_lib::document::{Document, Edit, NewMask};
use shade_lib::{
    AdjustmentOp, ColorParams, ColorSpace, FloatImage, HslParams, LayerId, LayerStack,
    OutputFormat, PixelRect, PreviewQuality, RenderRequest, Renderer, TextureId, ToneParams,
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
    let sources = HashMap::from([(TEXTURE_ID, make_image(WIDTH, HEIGHT))]);
    let rgba = RenderRequest::full(WIDTH, HEIGHT);
    let bgra = RenderRequest {
        format: OutputFormat::Bgra8Display(ColorSpace::Srgb),
        ..rgba.clone()
    };
    let interactive = RenderRequest {
        quality: PreviewQuality::Interactive,
        ..bgra.clone()
    };

    let mut checksum = 0usize;
    let mut render = |stack: &LayerStack, request: &RenderRequest, i: u32| {
        let frame = rt.block_on(renderer.render(stack, &sources, request)).unwrap();
        checksum ^= black_box(frame.pixels[i as usize % frame.pixels.len()] as usize);
    };
    bench("render_rgba8_full", |i| {
        render(slider_doc(i as f32).stack(), &rgba, i)
    });
    bench("render_bgra8_full", |i| {
        render(slider_doc(i as f32).stack(), &interactive, i)
    });
    let mut doc = slider_doc(0.0);
    let masked = doc
        .apply(Edit::AddAdjustmentLayer {
            ops: vec![tone(0.8, 0.1)],
        })
        .unwrap()
        .expect("adding a layer returns its id");
    doc.apply(Edit::SetMask {
        layer: masked,
        mask: NewMask::Brush,
    })
    .unwrap();
    bench("render_bgra8_brush_tile", |i| {
        let (x, y) = (300 + i * 40, 400 + i * 10);
        paint_dab(&mut doc, masked, x, y);
        let dirty = RenderRequest {
            dirty: Some(PixelRect {
                x: x - 32,
                y: y - 32,
                width: 64,
                height: 64,
            }),
            ..interactive.clone()
        };
        render(doc.stack(), &dirty, i)
    });
    bench("render_bgra8_brush_full_readback", |i| {
        let (x, y) = (300 + i * 40, 400 + i * 10);
        paint_dab(&mut doc, masked, x, y);
        render(doc.stack(), &interactive, i)
    });
    // A masked layer whose mask is unchanged between frames (slider drag on
    // a masked layer): the mask texture is reused instead of re-uploaded.
    bench("render_bgra8_masked_unchanged", |i| {
        render(doc.stack(), &interactive, i)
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

fn paint_dab(doc: &mut Document, layer: LayerId, cx: u32, cy: u32) {
    doc.apply(Edit::StampBrush {
        layer,
        cx: cx as f32,
        cy: cy as f32,
        radius: 24.0,
        softness: 0.0,
        erase: false,
    })
    .unwrap();
}

fn slider_ops(step: f32) -> Vec<AdjustmentOp> {
    vec![
        tone((step * 0.23).sin() * 1.2, (step * 0.17).cos() * 0.25),
        AdjustmentOp::Color(ColorParams {
            saturation: 1.0 + (step * 0.11).sin() * 0.25,
            vibrancy: 0.22,
            temperature: (step * 0.07).cos() * 0.18,
            tint: 0.0,
            ..ColorParams::NEUTRAL
        }),
        AdjustmentOp::Hsl(HslParams {
            red_sat: 0.08,
            green_lum: -0.03,
            blue_hue: 0.04,
            ..HslParams::default()
        }),
    ]
}

fn slider_doc(step: f32) -> Document {
    let mut doc = Document::with_base_image(TEXTURE_ID, WIDTH, HEIGHT);
    doc.apply(Edit::AddAdjustmentLayer {
        ops: slider_ops(step),
    })
    .unwrap();
    doc
}

fn tone(exposure: f32, contrast: f32) -> AdjustmentOp {
    AdjustmentOp::Tone(ToneParams {
        exposure,
        contrast,
        blacks: -0.02,
        whites: 0.03,
        highlights: -0.08,
        shadows: 0.05,
        ..ToneParams::NEUTRAL
    })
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
