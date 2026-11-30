//! GPU encoding of rendered pixels to display BGRA8 / RGBA8.

use crate::{
    color_transform::ColorTransformUniform, context::create_upload_buffer,
    preview::PixelRect, GpuContext,
};
use shade_lib::ColorSpace;
use wgpu::*;

const SHADER: &str = include_str!("../shaders/preview_encode.wgsl");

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
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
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
