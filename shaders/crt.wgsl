// A curved tube with scan lines, a slot mask and light bleeding from bright areas.
const CURVE = vec2f(0.022, 0.030);
const BEAM = 0.32;
const MASK = 0.22;
const GLOW = 0.22;

fn blurred(image: texture_2d<f32>, uv: vec2f, step: vec2f) -> vec3f {
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = -6; i <= 6; i++) {
        let weight = exp(-f32(i * i) / 14.0);
        sum += weight * textureSampleLevel(image, smooth_sampler, uv + f32(i) * step, 0.0).rgb;
        total += weight;
    }
    return sum / total;
}
@fragment
fn glow_across(in: Input) -> @location(0) vec4f {
    return vec4f(to_light(blurred(scene, in.uv, vec2f(0.8 / SIZE.x, 0.0))), 1.0);
}
@fragment
fn glow_down(in: Input) -> @location(0) vec4f {
    return vec4f(blurred(previous, in.uv, vec2f(0.0, 0.8 / SIZE.y)), 1.0);
}
@fragment
fn main(in: Input) -> @location(0) vec4f {
    let from_middle = in.uv * 2.0 - 1.0;
    let uv = (from_middle * (1.0 + CURVE * from_middle.yx * from_middle.yx)) * 0.5 + 0.5;
    let p = uv * SIZE;
    // Smooth along the line, two neighboring lines above each other.
    let row = floor(p.y - 0.5);
    var light = vec3f(0.0);
    for (var i = 0.0; i < 2.0; i += 1.0) {
        let across = sharp_uv(uv).x * 0.5 + uv.x * 0.5;
        let c = to_light(textureSampleLevel(scene, smooth_sampler, vec2f(across, (row + i + 0.5) / SIZE.y), 0.0).rgb);
        // Bright beams are wider.
        let width = BEAM * (0.75 + 0.45 * max(c.r, max(c.g, c.b)));
        let d = (p.y - row - i - 0.5) / width;
        light += c * exp(-0.5 * d * d);
    }
    let pixel = vec2i(in.uv * frame.output);
    let slot = (pixel.x + 3 * (pixel.y / 4 % 2)) % 3;
    let mask = vec3f(vec3i(slot) == vec3i(0, 1, 2));
    light *= mix(vec3f(1.0), 3.0 * mask, MASK) * 1.35;
    light += GLOW * textureSampleLevel(previous, smooth_sampler, uv, 0.0).rgb;
    let border = min(uv, 1.0 - uv) * frame.output;
    light *= clamp(min(border.x, border.y) + 0.5, 0.0, 1.0);
    let corner = 1.0 - 0.12 * dot(from_middle * from_middle, from_middle * from_middle);
    return vec4f(to_screen(light * corner), 1.0);
}
