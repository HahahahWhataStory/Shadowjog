// Put in front of every effect in shaders/. See shaders/README.md.
struct Frame {
    /// Size of the picture on the screen, in pixels.
    output: vec2f,
    /// Seconds of play, and the number of the frame.
    time: f32,
    number: f32,
}
struct Input {
    @builtin(position) position: vec4f,
    /// 0 to 1 from the top left. Multiply with frame.output to get pixels.
    @location(0) uv: vec2f,
}
const BACKDROP = 0u;
const SPRITE = 5u;

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var background: texture_2d<f32>;
@group(0) @binding(3) var info: texture_2d<u32>;
@group(0) @binding(4) var previous: texture_2d<f32>;
@group(0) @binding(5) var smooth_sampler: sampler;
@group(0) @binding(6) var pixel_sampler: sampler;

@vertex
fn effect_corner(@builtin(vertex_index) i: u32) -> Input {
    let uv = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0;
    return Input(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
fn inside_scene(p: vec2i) -> vec2i {
    return clamp(p, vec2i(0), vec2i(SIZE) - 1);
}
fn scene_at(p: vec2i) -> vec3f {
    return textureLoad(scene, inside_scene(p), 0).rgb;
}
fn info_at(p: vec2i) -> vec4u {
    return textureLoad(info, inside_scene(p), 0);
}
/// Linear light, and back to the values that the screen expects.
fn to_light(c: vec3f) -> vec3f {
    return pow(max(c, vec3f(0.0)), vec3f(2.2));
}
fn to_screen(c: vec3f) -> vec3f {
    return pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.2));
}
/// Where to sample smoothly to get square pixels with clean edges at any size.
fn sharp_uv(uv: vec2f) -> vec2f {
    let p = uv * SIZE;
    let scale = max(frame.output / SIZE, vec2f(1.0));
    let from_middle = fract(p) - 0.5;
    let edge = clamp((abs(from_middle) - 0.5) * scale + 0.5, vec2f(0.0), vec2f(0.5));
    return (floor(p) + 0.5 + sign(from_middle) * edge) / SIZE;
}
fn sharp(uv: vec2f) -> vec3f {
    return textureSampleLevel(scene, smooth_sampler, sharp_uv(uv), 0.0).rgb;
}
