// LUT-based curves: 256-entry float array per channel (R, G, B) plus master
// Input: float texture, Output: rgba16float storage texture
// Bindings: input_tex, output_tex, lut_r (array<f32,256>), lut_g, lut_b, lut_master
//
// Like a Lightroom / Resolve tone curve, the LUT works on display-encoded
// values: each ACEScct channel is decoded to linear, sRGB-encoded (0.5 = an
// on-screen midtone, 1.0 = display white), mapped, and converted back. Values
// past white continue along the curve's end slope.

struct CurvesParams {
    apply_per_channel: u32,  // 1 = per-channel, 0 = master only
};

@group(0) @binding(0) var input_tex: texture_2d<f32>;
@group(0) @binding(1) var output_tex: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<storage, read> lut_r: array<f32, 256>;
@group(0) @binding(3) var<storage, read> lut_g: array<f32, 256>;
@group(0) @binding(4) var<storage, read> lut_b: array<f32, 256>;
@group(0) @binding(5) var<storage, read> lut_master: array<f32, 256>;
@group(0) @binding(6) var<uniform> params: CurvesParams;

fn acescct_to_linear(v: f32) -> f32 {
    if v < 0.1552511416 {
        return (v - 0.0729055342) / 10.5402377417;
    }
    return pow(2.0, v * 17.52 - 9.72);
}

fn linear_to_acescct(v: f32) -> f32 {
    if v <= 0.0078125 {
        return 10.5402377417 * v + 0.0729055342;
    }
    return (log2(v) + 9.72) / 17.52;
}

// sRGB transfer, mirrored for negative values.
fn linear_to_display(v: f32) -> f32 {
    let a = abs(v);
    let e = select(a * 12.92, 1.055 * pow(a, 1.0 / 2.4) - 0.055, a > 0.0031308);
    return sign(v) * e;
}

fn display_to_linear(v: f32) -> f32 {
    let a = abs(v);
    let l = select(a / 12.92, pow((a + 0.055) / 1.055, 2.4), a > 0.04045);
    return sign(v) * l;
}

fn sample_lut(val: f32) -> f32 {
    let idx = val * 255.0;
    if (idx <= 0.0) {
        let slope = lut_master[1] - lut_master[0];
        return lut_master[0] + slope * idx;
    }
    if (idx >= 255.0) {
        let slope = lut_master[255] - lut_master[254];
        return lut_master[255] + slope * (idx - 255.0);
    }
    let lo = u32(floor(idx));
    let hi = lo + 1u;
    return mix(lut_master[lo], lut_master[hi], fract(idx));
}

fn sample_lut_r(val: f32) -> f32 {
    let idx = val * 255.0;
    if (idx <= 0.0) {
        let slope = lut_r[1] - lut_r[0];
        return lut_r[0] + slope * idx;
    }
    if (idx >= 255.0) {
        let slope = lut_r[255] - lut_r[254];
        return lut_r[255] + slope * (idx - 255.0);
    }
    let lo = u32(floor(idx));
    let hi = lo + 1u;
    return mix(lut_r[lo], lut_r[hi], fract(idx));
}

fn sample_lut_g(val: f32) -> f32 {
    let idx = val * 255.0;
    if (idx <= 0.0) {
        let slope = lut_g[1] - lut_g[0];
        return lut_g[0] + slope * idx;
    }
    if (idx >= 255.0) {
        let slope = lut_g[255] - lut_g[254];
        return lut_g[255] + slope * (idx - 255.0);
    }
    let lo = u32(floor(idx));
    let hi = lo + 1u;
    return mix(lut_g[lo], lut_g[hi], fract(idx));
}

fn sample_lut_b(val: f32) -> f32 {
    let idx = val * 255.0;
    if (idx <= 0.0) {
        let slope = lut_b[1] - lut_b[0];
        return lut_b[0] + slope * idx;
    }
    if (idx >= 255.0) {
        let slope = lut_b[255] - lut_b[254];
        return lut_b[255] + slope * (idx - 255.0);
    }
    let lo = u32(floor(idx));
    let hi = lo + 1u;
    return mix(lut_b[lo], lut_b[hi], fract(idx));
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(input_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let input = textureLoad(input_tex, vec2<i32>(gid.xy), 0);
    var d = vec3<f32>(
        linear_to_display(acescct_to_linear(input.r)),
        linear_to_display(acescct_to_linear(input.g)),
        linear_to_display(acescct_to_linear(input.b)),
    );
    d = vec3<f32>(sample_lut(d.r), sample_lut(d.g), sample_lut(d.b));
    if (params.apply_per_channel == 1u) {
        d = vec3<f32>(sample_lut_r(d.r), sample_lut_g(d.g), sample_lut_b(d.b));
    }
    let c = vec3<f32>(
        linear_to_acescct(display_to_linear(d.r)),
        linear_to_acescct(display_to_linear(d.g)),
        linear_to_acescct(display_to_linear(d.b)),
    );
    textureStore(output_tex, vec2<i32>(gid.xy), vec4<f32>(c, input.a));
}
