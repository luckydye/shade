use crate::{
    color_transform::ColorTransformUniform, context::create_upload_buffer, GpuContext,
};
use shade_lib::{ColorMatrix3x3, ColorSpace};
use wgpu::*;

const SHADER: &str = include_str!("../shaders/preview_encode.wgsl");

/// Edge length of the tile grid dirty rects are snapped to.
pub const PREVIEW_TILE_SIZE: u32 = 512;

/// A region of the canvas, in source-image pixel coordinates. May extend
/// beyond the canvas; the area outside renders transparent.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What [`crate::Renderer::render`] renders: `region` of the canvas at
/// `width`×`height` output pixels, in `format`.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderRequest {
    /// Size of the canvas (the base image) the stack's coordinates refer to.
    pub canvas_width: u32,
    pub canvas_height: u32,
    /// The part of the canvas to render. `None`: the whole canvas.
    pub region: Option<Region>,
    /// Output size in pixels.
    pub width: u32,
    pub height: u32,
    pub quality: PreviewQuality,
    /// Output rect that changed (e.g. brush stroke bounds). It is snapped to
    /// the `PREVIEW_TILE_SIZE` grid and only that rect is returned. `None`:
    /// the whole output.
    pub dirty: Option<PixelRect>,
    pub format: OutputFormat,
}

impl RenderRequest {
    /// The whole canvas at its own size, at final quality, as sRGB RGBA8.
    pub fn full(canvas_width: u32, canvas_height: u32) -> Self {
        Self {
            canvas_width,
            canvas_height,
            region: None,
            width: canvas_width,
            height: canvas_height,
            quality: PreviewQuality::Final,
            dirty: None,
            format: OutputFormat::Rgba8Srgb,
        }
    }
}

/// Pixel format of a [`RenderOutput`]. Every format is tightly packed, in
/// native byte order.
#[derive(Clone, Debug, PartialEq)]
pub enum OutputFormat {
    /// RGBA8, sRGB-encoded, straight alpha.
    Rgba8Srgb,
    /// BGRA8 encoded for display in `ColorSpace::Srgb` or
    /// `ColorSpace::DisplayP3`, straight alpha. Encoded on the GPU; the
    /// format for interactive previews.
    Bgra8Display(ColorSpace),
    /// RGBA half floats (`f16` bits) in linear light, premultiplied alpha,
    /// unclamped. The matrix takes linear AP1 to the output primaries, e.g.
    /// [`ColorMatrix3x3::AP1_TO_DISPLAY_P3`]. The format of
    /// [`crate::Renderer::render_to_texture`].
    RgbaF16Linear(ColorMatrix3x3),
    /// RGBA `f32` in the ACEScct working space, straight alpha. Convert with
    /// [`crate::from_acescct_f32`].
    RgbaF32AcesCct,
}

impl OutputFormat {
    pub fn bytes_per_pixel(&self) -> u32 {
        match self {
            OutputFormat::Rgba8Srgb | OutputFormat::Bgra8Display(_) => 4,
            OutputFormat::RgbaF16Linear(_) => 8,
            OutputFormat::RgbaF32AcesCct => 16,
        }
    }
}

/// Rendered pixels of `rect` of the output, in the requested
/// [`OutputFormat`], with a stride of `rect.width * bytes_per_pixel`.
pub struct RenderOutput {
    pub rect: PixelRect,
    pub pixels: Vec<u8>,
}

/// `Interactive` runs every op at output resolution. `Final` pre-applies the
/// leading ops of the first adjustment layer at source resolution (matches export).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewQuality {
    Interactive,
    Final,
}

/// Rectangle in output pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    /// All of a `width`×`height` output.
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    /// The smallest rect containing both.
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: (self.x + self.width).max(other.x + other.width) - x,
            height: (self.y + self.height).max(other.y + other.height) - y,
        }
    }

    /// Grow to the enclosing `PREVIEW_TILE_SIZE` tile grid, clamped to `width`×`height`.
    pub fn snap_to_tiles(self, width: u32, height: u32) -> PixelRect {
        assert!(
            self.width > 0 && self.height > 0,
            "dirty rect must not be empty"
        );
        assert!(
            self.x < width && self.y < height,
            "dirty rect origin outside output"
        );
        let t = PREVIEW_TILE_SIZE;
        let x0 = self.x / t * t;
        let y0 = self.y / t * t;
        let x1 = (self.x + self.width)
            .div_ceil(t)
            .saturating_mul(t)
            .min(width);
        let y1 = (self.y + self.height)
            .div_ceil(t)
            .saturating_mul(t)
            .min(height);
        PixelRect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PreviewEncodeUniform {
    pub origin: [u32; 2],
    pub size: [u32; 2],
    pub row0: [f32; 4],
    pub row1: [f32; 4],
    pub row2: [f32; 4],
    pub bgra: u32,
    pub _pad: [u32; 3],
}

/// Persistent GPU buffers for preview readback; grown on demand, never shrunk.
pub struct PreviewReadback {
    pub storage: Buffer,
    pub map: Buffer,
    pub capacity: u64,
}

impl PreviewReadback {
    pub fn new(device: &Device, capacity: u64) -> Self {
        Self {
            storage: device.create_buffer(&BufferDescriptor {
                label: Some("preview encode storage"),
                size: capacity,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            map: device.create_buffer(&BufferDescriptor {
                label: Some("preview readback"),
                size: capacity,
                usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            capacity,
        }
    }
}

pub struct PreviewEncodePipeline {
    pub pipeline: ComputePipeline,
    pub bgl: BindGroupLayout,
}

impl PreviewEncodePipeline {
    pub fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("preview_encode"),
            source: ShaderSource::Wgsl(SHADER.into()),
        });
        let bgl = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("preview_encode_bgl"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("preview_encode_pipeline"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, bgl }
    }

    /// Encode `rect` of the ACEScct `input_tex` to display BGRA8 (`bgra`) or
    /// RGBA8 in `readback.storage` and copy it into `readback.map`, in one
    /// submission.
    pub fn encode(
        &self,
        ctx: &GpuContext,
        input_tex: &Texture,
        rect: PixelRect,
        display: &ColorSpace,
        bgra: bool,
        readback: &PreviewReadback,
    ) {
        assert!(
            matches!(display, ColorSpace::Srgb | ColorSpace::DisplayP3),
            "preview display space must be Srgb or DisplayP3, got {display:?}"
        );
        assert!(
            rect.x + rect.width <= input_tex.width()
                && rect.y + rect.height <= input_tex.height(),
            "preview rect exceeds rendered texture"
        );
        let bytes = u64::from(rect.width) * u64::from(rect.height) * 4;
        assert!(
            bytes <= readback.capacity,
            "preview readback buffer too small"
        );
        let matrix = ColorTransformUniform::from_linear_srgb(display);
        let uniform = PreviewEncodeUniform {
            origin: [rect.x, rect.y],
            size: [rect.width, rect.height],
            row0: matrix.row0,
            row1: matrix.row1,
            row2: matrix.row2,
            bgra: u32::from(bgra),
            _pad: [0; 3],
        };
        let device = &ctx.device;
        let ubuf = create_upload_buffer(
            device,
            &ctx.queue,
            "preview_encode_uniform",
            bytemuck::bytes_of(&uniform),
            BufferUsages::UNIFORM,
        );
        let in_view = input_tex.create_view(&Default::default());
        let bg = device.create_bind_group(&BindGroupDescriptor {
            label: Some("preview_encode_bg"),
            layout: &self.bgl,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&in_view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Buffer(BufferBinding {
                        buffer: &readback.storage,
                        offset: 0,
                        size: BufferSize::new(bytes),
                    }),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: ubuf.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("preview_encode_enc"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("preview_encode_pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(
                rect.width.div_ceil(16),
                rect.height.div_ceil(16),
                1,
            );
        }
        encoder.copy_buffer_to_buffer(&readback.storage, 0, &readback.map, 0, bytes);
        ctx.queue.submit(Some(encoder.finish()));
    }
}
