struct ModData {
    camera: vec2f,
    margin: f32,
    scene_id: f32,
    params: array<vec4f, 32>,
}
@group(1) @binding(0) var<uniform> game: ModData;
@group(1) @binding(1) var art: texture_2d<f32>;

// Source graphics for the two map layers. Two 16-bit cells share a word.
@group(1) @binding(2) var<storage, read> mod_tiles: array<u32>;

fn map_tile(world: vec2f, layer: u32) -> u32 {
    let cell = vec2i(floor(world / 8.0)) + vec2i(MAP_BORDER, 0);
    if layer < 1u || layer > 2u || any(cell < vec2i(0)) || any(cell >= MAP_SIZE) {
        return 0u;
    }
    let i = (i32(layer - 1u) * MAP_SIZE.x + cell.x) * MAP_SIZE.y + cell.y;
    return extractBits(mod_tiles[i >> 1u], u32(i & 1) * 16u, 16u);
}

// Coordinates are relative to the screen. Negative rows are valid up to
// the top of the extra map area. The border outside that area is empty.
@group(1) @binding(3) var world_scene: texture_2d<f32>;

fn world_offset() -> vec2i {
    return vec2i(0, i32(textureDimensions(world_scene).y) - i32(SIZE.y));
}
fn world_layer(p: vec2i) -> u32 {
    let q = p + world_offset();
    if any(q < vec2i(0)) || any(q >= vec2i(textureDimensions(world_scene))) { return BACKDROP; }
    return u32(round(textureLoad(world_scene, q, 0).a * 255.0));
}
fn world_color(p: vec2f) -> vec3f {
    let uv = (p + vec2f(world_offset()) + 0.5) / vec2f(textureDimensions(world_scene));
    return textureSampleLevel(world_scene, smooth_sampler, uv, 0.0).rgb;
}

@fragment
fn mod_pixel(in: Input) -> @location(0) vec4f {
    let p = vec2i(in.position.xy);
    let world = vec2f(p) + game.camera + vec2f(-game.margin, 1.0);
    let layer = info_at(p);
    let color = scene_at(p);
    let brightness = f32(layer.w) / 15.0;
    let result = shade(p, world, color);
    // Keep windows, borders and blanking intact. Fade emitted light too.
    return vec4f(select(clamp(result, vec3f(0.0), vec3f(brightness)), color,
        layer.x == 3u || layer.w == 0u), 1.0);
}
