// ACEScct working space → display (sRGB / Display P3) BGRA8 or RGBA8, packed into a
// tightly-strided storage buffer so readback needs no per-pixel CPU work.

struct PreviewEncodeParams {
    // Top-left of the encoded rect inside the input texture.
    origin: vec2<u32>,
    // Encoded rect size; output row stride is size.x pixels.
    size: vec2<u32>,
    // AP1 linear → display linear matrix rows (xyz + padding).
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
    // 1: B, G, R, A byte order; 0: R, G, B, A.
    bgra: u32,
};

@group(0) @binding(0) var input_tex: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> output: array<u32>;
@group(0) @binding(2) var<uniform> params: PreviewEncodeParams;

fn acescct_to_linear(v: f32) -> f32 {
    if v < 0.1552511416 {
        return (v - 0.0729055342) / 10.5402377417;
    }
    return pow(2.0, v * 17.52 - 9.72);
}

fn linear_to_srgb(v: f32) -> f32 {
    let c = max(v, 0.0);
    return select(c * 12.92, 1.055 * pow(c, 1.0 / 2.4) - 0.055, c > 0.0031308);
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= params.size.x || gid.y >= params.size.y { return; }
    let c = textureLoad(input_tex, vec2<i32>(params.origin + gid.xy), 0);
    let linear = vec3<f32>(
        acescct_to_linear(c.r),
        acescct_to_linear(c.g),
        acescct_to_linear(c.b),
    );
    let r = linear_to_srgb(dot(params.row0.xyz, linear));
    let g = linear_to_srgb(dot(params.row1.xyz, linear));
    let b = linear_to_srgb(dot(params.row2.xyz, linear));
    // pack4x8unorm puts the first component in the lowest byte, which comes
    // first in memory on little-endian.
    let pixel = select(vec4<f32>(r, g, b, c.a), vec4<f32>(b, g, r, c.a), params.bgra == 1u);
    output[gid.y * params.size.x + gid.x] = pack4x8unorm(pixel);
}
