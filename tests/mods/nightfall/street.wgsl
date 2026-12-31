// Stable map-space noise. Only drop births and falling rain depend on time.
fn noise(p: vec2f) -> f32 {
    var q = fract(p.xyx * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Surface response by source tile. Asphalt holds water, grass absorbs it.
fn surface(tile: u32) -> f32 {
    if tile == 0x171fu { return 1.0; }
    if (tile >= 0xf26u && tile <= 0xfacu) || (tile >= 0x6feu && tile <= 0x749u)
        || (tile >= 0x8aau && tile <= 0x8b1u) || (tile >= 0x1797u && tile <= 0x179eu)
        || (tile >= 0x376u && tile <= 0x37du) { return 0.74; }
    if (tile >= 0x798u && tile <= 0x7a3u) || (tile >= 0x177au && tile <= 0x1780u)
        || (tile >= 0x1680u && tile <= 0x1691u) { return 0.44; }
    if tile >= 0x1648u && tile <= 0x164fu { return 0.39; }
    if tile >= 0x16c7u && tile <= 0x16ceu { return 0.17; }
    return 0.0;
}

// Broad, stationary patches fill and evaporate at slightly different rates.
fn pooling(world: vec2f) -> f32 {
    let q = world * vec2f(0.055, 0.12);
    let cell = floor(q);
    let f = smoothstep(vec2f(0.0), vec2f(1.0), fract(q));
    let a = mix(noise(cell), noise(cell + vec2f(1, 0)), f.x);
    let b = mix(noise(cell + vec2f(0, 1)), noise(cell + 1.0), f.x);
    return mix(a, b, f.y);
}

// A discrete impact produces a travelling crest and trough. Evaluate the
// normal map analytically in the ground plane (2:1 isometric projection).
fn ripple_normal(world: vec2f, rain: f32) -> vec3f {
    let point = world * vec2f(1.0, 2.0);
    var slope = vec2f(0.0);
    for (var i = 0; i < 2; i++) {
        let q = point + vec2f(13.0, 11.0) * f32(i);
        let cell = floor(q / 26.0);
        let clock = frame.time * 1.35 + noise(cell + 19.0);
        let seed = cell + floor(clock) * vec2f(17.0, 31.0);
        if noise(seed) >= rain * 0.25 { continue; }
        let center = vec2f(8.0) + 10.0 * vec2f(noise(seed + 3.0), noise(seed + 11.0));
        let offset = q - cell * 26.0 - center;
        let age = fract(clock);
        let r = length(offset);
        let d = r - (0.7 + 6.5 * age);
        let wave = d * exp(-0.88 * d * d) * (1.0 - smoothstep(0.12, 1.0, age)) * smoothstep(0.0, 0.09, age);
        slope += offset / max(0.5, r) * wave;
    }
    return normalize(vec3f(slope, 1.0));
}

// A small bilinear blur spreads out with distance from the contact point.
fn blurred_world(p: vec2f, distance: f32) -> vec3f {
    let radius = vec2f(0.65, 0.45) + vec2f(1.0, 0.65) * distance;
    let other = radius * vec2f(1.0, -1.0);
    return world_color(p) * 0.36
        + (world_color(p + radius) + world_color(p - radius)
        + world_color(p + other) + world_color(p - other)) * 0.16;
}

// Search the map and actor image, including the area above the viewport.
// The pointer, health bar and menus are never drawn into this image.
fn reflection(p: vec2i, world: vec2f, shift: vec2f) -> vec3f {
    for (var h = 1; h <= 52; h++) {
        let kind = world_layer(p - vec2i(0, h));
        if kind == BACKDROP { break; }
        if kind == SPRITE || surface(map_pixel_tile(world - vec2f(0.0, f32(h)), kind)) == 0.0 {
            // Mirror around the half-pixel boundary between the object and ground.
            let source = vec2f(p - vec2i(0, 2 * h - 1)) + shift;
            let fade = smoothstep(4.0, 52.0, f32(h));
            return blurred_world(source, fade) * (1.0 - fade);
        }
    }
    return vec3f(0.0);
}

fn lamp(world: vec2f, points: vec4f, wet: f32, shift: f32, grain: f32) -> vec3f {
    let bulb = world - points.xy;
    let foot = world - points.zw;
    let halo = exp(-length(bulb) * 0.12);
    let pool = exp(-length(foot * vec2f(0.045, 0.085)));
    let dx = foot.x + shift;
    let streak = exp(-abs(dx) * 0.20 - abs(foot.y) * 0.018)
        * smoothstep(0.0, 9.0, foot.y) * grain * wet;
    return vec3f(1.0, 0.76, 0.50) * (halo * 0.95 + pool * 0.46 + streak * 1.65);
}

fn shade(p: vec2i, world: vec2f, color: vec3f) -> vec3f {
    let sky = game.params[0];
    let layer = info_at(p);
    if layer.x == BACKDROP || layer.x == 3u { return color; }
    let night = vec3f(0.40, 0.49, 0.76);
    let sun = mix(night, vec3f(1.0), sky.x) + vec3f(0.27, 0.08, -0.07) * sky.y;
    var c = color * sun * (1.0 - 0.18 * sky.z);
    let multiplier = game.params[1].y;
    let material = surface(map_pixel_tile(world, layer.x));
    var wet = material * sky.w;
    var shift = vec2f(0.0);
    let grain = noise(floor(world * vec2f(0.24, 1.0)));
    if wet > 0.0 {
        wet *= 0.32 + 0.68 * smoothstep(0.12, 0.89, pooling(world) + sky.w * 0.22);
        let n = ripple_normal(world, sky.z);
        shift = vec2f((grain - 0.5) * 5.0, 0.0) + n.xy * vec2f(14.0, 8.0);
        var mirrored = vec3f(0.0);
        if multiplier > 0.0 {
            mirrored = multiplier * reflection(p, world, shift);
        }
        let sheen = vec3f(0.40, 0.59, 0.95) * (0.046 + 0.027 * grain + 0.48 * max(0.0, n.y - n.x) + 0.35 * (1.0 - n.z));
        c = c * (1.0 - wet * 0.32) + wet * (sheen + mirrored * sun * 0.68);
    }
    for (var i = 0; i < i32(game.params[1].x); i++) {
        let light = lamp(world, game.params[2 + i], wet * multiplier, shift.x, mix(0.5, grain, 0.68));
        c += light * (1.0 - sky.x) * (0.45 + color);
    }
    let falling = vec2f(world.x + world.y * 0.18, world.y - 133.0 * frame.time);
    let cell = floor(falling / vec2f(1.0, 8.0));
    if noise(cell) < sky.z * 0.038 && fract(falling.y / 8.0) < 0.42 {
        c += vec3f(0.10, 0.14, 0.20) * noise(cell + 7.0) * sky.z;
    }
    return c;
}
