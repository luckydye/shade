struct CompositeParams {
    opacity: f32,
    blend_mode: u32,  // 0=Normal, 1=Multiply, 2=Screen, 3=Overlay, 4=SoftLight, 5=Luminosity
    // bit 0 = has mask, bit 1 = invert it, bit 2 = isolated group target
    // (straight-alpha, maybe transparent), bit 3 = the layer is an adjustment
    mask_flags: u32,
    layer_premultiplied: u32,  // 0 = straight-alpha ACEScct, 1 = premultiplied ACEScct (text)
    // The canvas-pixel region this composite target maps onto, used to project an
    // output texel back into the full-resolution mask. xy = origin, zw = size.
    crop: vec4<f32>,
};

@group(0) @binding(0) var base_tex: texture_2d<f32>;
@group(0) @binding(1) var layer_tex: texture_2d<f32>;
@group(0) @binding(2) var mask_tex: texture_2d<f32>;
@group(0) @binding(3) var output_tex: texture_storage_2d<rgba32float, write>;
@group(0) @binding(4) var<uniform> params: CompositeParams;
@group(0) @binding(5) var mask_samp: sampler;

// ACEScct ↔ linear AP1. Matches the CPU functions in `color.rs` exactly so
// round-tripping a pixel through this shader is bit-identical to bypassing it.
fn acescct_to_linear(v: vec3<f32>) -> vec3<f32> {
    let lin = (v - vec3<f32>(0.072905534)) / 10.54023774;
    let log = exp2(v * 17.52 - 9.72);
    return select(log, lin, v < vec3<f32>(0.155251141));
}
fn linear_to_acescct(v: vec3<f32>) -> vec3<f32> {
    let lin = 10.54023774 * v + vec3<f32>(0.072905534);
    let log = (log2(max(v, vec3<f32>(1.17549435e-38))) + 9.72) / 17.52;
    return select(log, lin, v <= vec3<f32>(0.0078125));
}

fn blend_normal(base: vec3<f32>, layer: vec3<f32>) -> vec3<f32> { return layer; }
fn blend_multiply(base: vec3<f32>, layer: vec3<f32>) -> vec3<f32> { return base * layer; }
fn blend_screen(base: vec3<f32>, layer: vec3<f32>) -> vec3<f32> { return 1.0 - (1.0 - base) * (1.0 - layer); }
fn blend_overlay(base: vec3<f32>, layer: vec3<f32>) -> vec3<f32> {
    return select(
        2.0 * base * layer,
        1.0 - 2.0 * (1.0 - base) * (1.0 - layer),
        base > vec3<f32>(0.5)
    );
}
fn blend_soft_light(base: vec3<f32>, layer: vec3<f32>) -> vec3<f32> {
    return select(
        base - (1.0 - 2.0 * layer) * base * (1.0 - base),
        base + (2.0 * layer - 1.0) * (sqrt(base) - base),
        layer > vec3<f32>(0.5)
    );
}
fn blend_luminosity(base: vec3<f32>, layer: vec3<f32>) -> vec3<f32> {
    let base_lum = dot(base, vec3<f32>(0.299, 0.587, 0.114));
    let layer_lum = dot(layer, vec3<f32>(0.299, 0.587, 0.114));
    return base + vec3<f32>(layer_lum - base_lum);
}

fn apply_blend(base: vec3<f32>, layer: vec3<f32>, mode: u32) -> vec3<f32> {
    switch(mode) {
        case 1u: { return blend_multiply(base, layer); }
        case 2u: { return blend_screen(base, layer); }
        case 3u: { return blend_overlay(base, layer); }
        case 4u: { return blend_soft_light(base, layer); }
        case 5u: { return blend_luminosity(base, layer); }
        default: { return blend_normal(base, layer); }
    }
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(base_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let p = vec2<i32>(gid.xy);
    let base = textureLoad(base_tex, p, 0);
    let layer = textureLoad(layer_tex, p, 0);

    var mask_val: f32 = 1.0;
    if ((params.mask_flags & 1u) != 0u) {
        // The mask is bound at its native (full canvas) resolution. Project this
        // output texel's centre through the crop region into canvas-pixel space,
        // then normalise by the mask's own dimensions so the linear sampler
        // bilinearly filters it — no CPU-side nearest-neighbour resample.
        let target_dims = vec2<f32>(textureDimensions(base_tex));
        let mask_dims = vec2<f32>(textureDimensions(mask_tex));
        let t = (vec2<f32>(gid.xy) + vec2<f32>(0.5)) / target_dims;
        let canvas_pos = params.crop.xy + t * params.crop.zw;
        let uv = canvas_pos / mask_dims;
        mask_val = textureSampleLevel(mask_tex, mask_samp, uv, 0.0).r;
        if ((params.mask_flags & 2u) != 0u) {
            mask_val = 1.0 - mask_val;
        }
    }

    if ((params.mask_flags & 4u) != 0u) {
        // Isolated group target: it starts transparent and stays straight-alpha,
        // so adjustments inside the group see true colours at soft edges.
        if ((params.mask_flags & 8u) != 0u) {
            // An adjustment recolours what is there and keeps its coverage.
            let w = mask_val * params.opacity;
            let adjusted = apply_blend(base.rgb, layer.rgb, params.blend_mode);
            textureStore(output_tex, p, vec4<f32>(mix(base.rgb, adjusted, w), base.a));
            return;
        }
        // Pixels: straight-alpha "over". Blend modes act on the covered part
        // only; text (premultiplied) mixes in linear light as below.
        let premult = params.layer_premultiplied == 1u;
        var cs = layer.rgb;
        if (premult) {
            cs = cs * select(0.0, 1.0 / layer.a, layer.a > 1.0 / 65536.0);
        }
        var cb = base.rgb;
        if (premult) {
            cs = acescct_to_linear(cs);
            cb = acescct_to_linear(cb);
        }
        let src_a = mask_val * params.opacity * layer.a;
        let blended = mix(cs, apply_blend(cb, cs, params.blend_mode), base.a);
        let out_a = src_a + base.a * (1.0 - src_a);
        var rgb = blended;
        if (out_a > 1.0 / 65536.0) {
            rgb = (blended * src_a + cb * base.a * (1.0 - src_a)) / out_a;
        }
        if (premult) {
            rgb = linear_to_acescct(rgb);
        }
        textureStore(output_tex, p, vec4<f32>(rgb, out_a));
        return;
    }

    if (params.layer_premultiplied == 1u) {
        // Text layer: rgb is premultiplied-in-ACEScct (encode(color)*cov).
        // Unpremultiply in ACEScct, then decode both base and layer to linear
        // AP1 so the partial-coverage mix happens in the only space where
        // alpha compositing is linearly correct. Mixing in ACEScct (log)
        // gave a geometric blend that read as a halo when an adjustment
        // layer above the text changed exposure.
        let cov = layer.a;
        let inv_cov = select(0.0, 1.0 / cov, cov > 1.0 / 65536.0);
        let layer_acescct = layer.rgb * inv_cov;
        let base_linear = acescct_to_linear(base.rgb);
        let layer_linear = acescct_to_linear(layer_acescct);
        let blended_linear = apply_blend(base_linear, layer_linear, params.blend_mode);
        let effective = mask_val * params.opacity * cov;
        let result_linear = mix(base_linear, blended_linear, effective);
        let result_rgb = linear_to_acescct(result_linear);
        let out_alpha = mix(base.a, 1.0, effective);
        textureStore(output_tex, p, vec4<f32>(result_rgb, out_alpha));
        return;
    }

    // Straight-alpha ACEScct path (image layers, adjustment results): preserve
    // the original behaviour so non-text compositing is unchanged.
    let blended = apply_blend(base.rgb, layer.rgb, params.blend_mode);
    let alpha = mask_val * params.opacity * layer.a;
    let out_alpha = mix(base.a, layer.a, alpha);
    let result = vec4<f32>(mix(base.rgb, blended, alpha), out_alpha);
    textureStore(output_tex, p, result);
}
