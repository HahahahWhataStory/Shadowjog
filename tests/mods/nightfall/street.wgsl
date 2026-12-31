// A lamp has a bright bulb, a pool on the pavement and a broken reflection.
fn lamp(world: vec2f, points: vec4f, wet: f32, ripple: vec2f) -> vec3f {
    if points.w == 0.0 { return vec3f(0.0); }
    let bulb = world - points.xy;
    let foot = world - points.zw;
    let halo = exp(-length(bulb) * 0.12);
    let pool = exp(-length(foot * vec2f(0.045, 0.085)));
    let dx = foot.x + (ripple.x - 0.5) * 13.0;
    let streak = exp(-abs(dx) * 0.18 - abs(foot.y) * 0.017)
        * smoothstep(0.0, 9.0, foot.y) * ripple.y * wet;
    return vec3f(1.0, 0.76, 0.50) * (halo * 0.95 + pool * 0.46 + streak * 1.65);
}

fn shade(p: vec2i, world: vec2f, color: vec3f) -> vec3f {
    let sky = game.params[0];
    let layer = info_at(p);
    if layer.x == BACKDROP { return color; }
    let night = vec3f(0.40, 0.49, 0.76);
    let sun = mix(night, vec3f(1.0), sky.x) + vec3f(0.27, 0.08, -0.07) * sky.y;
    var c = color * sun * (1.0 - 0.18 * sky.z);
    let tick = floor(frame.time * 9.0);
    let wave = textureLoad(art, vec2i(vec2f(floor(world.x / 5.0), world.y + tick)) & vec2i(63), 0).rg;
    let wet = select(sky.w, 0.0, layer.x == SPRITE);
    let lights = lamp(world, game.params[1], wet, wave)
        + lamp(world, game.params[2], wet, wave)
        + lamp(world, game.params[3], wet, wave);
    c += lights * (1.0 - sky.x) * (0.45 + color);
    // Each column of the noise tile gets its own drop lengths and spacing.
    let falling = vec2f(world.x + world.y * 0.18, world.y - 133.0 * frame.time);
    let cell = vec2i(floor(falling / vec2f(1.0, 8.0)));
    let drop = textureLoad(art, cell & vec2i(63), 0).ba;
    if drop.x < sky.z * 0.045 && fract(falling.y / 8.0) < 0.42 {
        c += vec3f(0.10, 0.14, 0.20) * drop.y * sky.z;
    }
    return c;
}
