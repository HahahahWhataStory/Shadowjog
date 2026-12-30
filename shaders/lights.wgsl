// Neon light that spreads, and soft shadows below the sprites. Text stays as it is.
const TEXT = 3u;
const SHADOW = 0.45;
const BLOOM = 0.85;

fn blurred(image: texture_2d<f32>, uv: vec2f, step: vec2f) -> vec3f {
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = -8; i <= 8; i++) {
        let weight = exp(-f32(i * i) / 24.0);
        sum += weight * textureSampleLevel(image, smooth_sampler, uv + f32(i) * step, 0.0).rgb;
        total += weight;
    }
    return sum / total;
}
/// What shines: bright or strongly colored, and not text.
fn emitted(p: vec2i) -> vec3f {
    if info_at(p).x == TEXT {
        return vec3f(0.0);
    }
    let c = scene_at(p);
    let high = max(c.r, max(c.g, c.b));
    let low = min(c.r, min(c.g, c.b));
    return to_light(c) * smoothstep(0.45, 0.95, high * (0.55 + 0.75 * (high - low)));
}
@fragment
fn bloom_across(in: Input) -> @location(0) vec4f {
    let at = in.uv * SIZE;
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = -10; i <= 10; i++) {
        let x = floor(at.x) + f32(i);
        let d = x + 0.5 - at.x;
        let weight = exp(-d * d / 24.0);
        sum += weight * emitted(vec2i(i32(x), i32(at.y)));
        total += weight;
    }
    return vec4f(sum / total, 1.0);
}
@fragment
fn bloom_down(in: Input) -> @location(0) vec4f {
    return vec4f(blurred(previous, in.uv, vec2f(0.0, 1.0 / SIZE.y)), 1.0);
}
@fragment
fn main(in: Input) -> @location(0) vec4f {
    let original = sharp(in.uv);
    let p = in.uv * SIZE;
    let here = info_at(vec2i(p));
    if here.x == TEXT {
        return vec4f(original, 1.0);
    }
    var light = to_light(original);
    if here.x != SPRITE {
        // A sprite up and to the left covers this place.
        var covered = 0.0;
        for (var i = 0; i < 16; i++) {
            let reach = vec2f(f32(i % 4), f32(i / 4)) - 1.5;
            let q = vec2i(floor(p - vec2f(2.5, 2.0) + reach));
            covered += f32(info_at(q).x == SPRITE);
        }
        light *= 1.0 - SHADOW * covered / 16.0;
    }
    light += BLOOM * textureSampleLevel(previous, smooth_sampler, in.uv, 0.0).rgb;
    // Roll off instead of clipping.
    light = select(light, 1.0 - 0.3 * exp((0.7 - light) / 0.3), light > vec3f(0.7));
    return vec4f(to_screen(light), 1.0);
}
