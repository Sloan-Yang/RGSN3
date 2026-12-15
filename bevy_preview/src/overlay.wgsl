@group(0) @binding(0) var<uniform> transform: vec4<f32>;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var image_sampler: sampler;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vertex(
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> Varyings {
    let clip = position * transform.xy + transform.zw;
    return Varyings(vec4<f32>(clip, 0.0, 1.0), uv, color);
}

// Both egui vertex colors and texture bytes are premultiplied sRGBA.
@fragment
fn gamma(v: Varyings) -> @location(0) vec4<f32> {
    return v.color * textureSample(image, image_sampler, v.uv);
}

// An sRGB output view applies its own transfer function on write.
@fragment
fn linear(v: Varyings) -> @location(0) vec4<f32> {
    let rgba = v.color * textureSample(image, image_sampler, v.uv);
    let low = rgba.rgb / 12.92;
    let high = pow((rgba.rgb + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return vec4<f32>(select(high, low, rgba.rgb <= vec3<f32>(0.04045)), rgba.a);
}
