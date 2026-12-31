struct ModData {
    camera: vec2f,
    margin: f32,
    scene_id: f32,
    params: array<vec4f, 32>,
}
@group(1) @binding(0) var<uniform> game: ModData;
@group(1) @binding(1) var art: texture_2d<f32>;

// Map cells, then TileSources records (top graphic and 64 pixel owners).
// Two 16-bit entries share a word.
@group(1) @binding(2) var<storage, read> mod_tiles: array<u32>;

fn mod_half(i: u32) -> u32 {
    return extractBits(mod_tiles[i >> 1u], (i & 1u) * 16u, 16u);
}

fn map_entry(world: vec2f, layer: u32) -> u32 {
    let cell = vec2i(floor(world / 8.0)) + vec2i(MAP_BORDER, 0);
    if layer < 1u || layer > 2u || any(cell < vec2i(0)) || any(cell >= MAP_SIZE) {
        return 0u;
    }
    let i = (i32(layer - 1u) * MAP_SIZE.x + cell.x) * MAP_SIZE.y + cell.y;
    return mod_half(u32(i));
}

fn source_base(entry: u32) -> u32 {
    return u32(2 * MAP_SIZE.x * MAP_SIZE.y) + 65u * (entry & 1023u);
}

fn map_tile(world: vec2f, layer: u32) -> u32 {
    return mod_half(source_base(map_entry(world, layer))) & 0x3fffu;
}

// The combined tile already includes each graphic's own flip. Apply the
// map cell's flip to the lookup, then compose flags for the caller.
fn map_pixel_source(world: vec2f, layer: u32) -> u32 {
    let entry = map_entry(world, layer);
    if (entry & 1023u) == 0u { return 0u; }
    let flips = vec2u((entry >> 14u) & 1u, entry >> 15u);
    let xy = (vec2u(vec2i(floor(world))) & vec2u(7u)) ^ (flips * 7u);
    let source = mod_half(source_base(entry) + 1u + 8u * xy.y + xy.x);
    return select(source ^ (entry & 0xc000u), 0u, source == 0u);
}

fn map_pixel_tile(world: vec2f, layer: u32) -> u32 {
    return map_pixel_source(world, layer) & 0x3fffu;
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
