struct ModData {
    camera: vec2f,
    margin: f32,
    scene_id: f32,
    params: array<vec4f, PARAM_ROWS>,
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

// What the picture shows at a map pixel, from the meshes of the map. In the
// world, x goes to the upper left, y to the upper right and z up. The viewer
// looks along (1, 1, -1). Needs `meshes = true` in the registration.
struct Surface {
    // 0 empty, 1 unknown, 2 top, 3 toward smaller x, 4 toward smaller y, 5 card, 6 stair rail.
    face: u32,
    normal: vec3f,
    position: vec3f,
}
// The point at a height that a map pixel shows, and the way back.
fn world_point(world: vec2f, z: f32) -> vec3f {
    let across = world.x - 384.0;
    let sum = 2.0 * (768.0 - world.y - z);
    return vec3f(sum - across, sum + across, 2.0 * z) / 2.0;
}
fn world_pixel(at: vec3f) -> vec2f {
    return vec2f(384.0 + at.y - at.x, 768.0 - (at.x + at.y) / 2.0 - at.z);
}
// The sign bit selects the axis along which the rail rises.
fn rail_gradient(at: u32) -> vec2f {
    let word = mod_tiles[at + 7u];
    let slope = bitcast<f32>(word & 0x7fffffffu);
    return select(vec2f(slope, 0), vec2f(0, slope), (word >> 31u) != 0u);
}
fn surface_word(world: vec2f) -> u32 {
    let q = vec2i(floor(world)) + vec2i(8 * MAP_BORDER, 0);
    if any(q < vec2i(0)) || any(q >= 8 * MAP_SIZE) { return 0u; }
    return mod_tiles[SURFACES + 4u + 8u * MESHES + u32(q.y * 8 * MAP_SIZE.x + q.x)];
}
fn map_surface(world: vec2f) -> Surface {
    let word = surface_word(world);
    let face = (word >> 16u) & 7u;
    var normals = array(vec3f(0, 0, 1), vec3f(-1, 0, 0), vec3f(0, -1, 0), vec3f(-0.7071, -0.7071, 0));
    let z = f32(extractBits(bitcast<i32>(word), 0u, 16u)) / 16.0;
    var normal = normals[clamp(face, 2u, 5u) - 2u];
    if face == 6u {
        let at = SURFACES + 4u + 8u * (word >> 19u);
        normal = normalize(vec3f(-rail_gradient(at), 1.0));
    }
    return Surface(face, normal, world_point(floor(world) + 0.5, z));
}
// Whether the part of a ray within the bounds of a kerb passes outside of one of
// its round corners. The radii are those of the artwork.
fn passes_corner(corners: u32, low: vec2f, high: vec2f, a: vec2f, b: vec2f) -> bool {
    for (var i = 0u; i < 4u; i++) {
        if ((corners >> i) & 1u) == 0u { continue; }
        let larger = vec2<bool>((i & 1u) != 0u, (i & 2u) != 0u);
        let inward = select(vec2f(1.0), vec2f(-1.0), larger);
        let radius = select(11.0, 7.0, i == 0u);
        let center = select(low, high, larger) + radius * inward;
        // From the center toward the corner.
        let p = (center - a) * inward;
        let q = (center - b) * inward;
        if any(min(p, q) < vec2f(0.0)) { continue; }
        let along = q - p;
        let t = clamp(-dot(p, along) / max(dot(along, along), 1e-5), 0.0, 1.0);
        if length(p + t * along) > radius { return true; }
    }
    return false;
}
// Whether a box, kerb, rail or card is between two points. The last three units before
// `to` do not count, so a surface does not shade itself.
fn mesh_blocks(origin: vec3f, to: vec3f) -> bool {
    let ray = to - origin;
    let end = 1.0 - 3.0 / max(length(ray), 3.0);
    let slope = 1.0 / select(ray, vec3f(1e-5), abs(ray) < vec3f(1e-5));
    for (var i = 0u; i < mod_tiles[SURFACES]; i++) {
        let at = SURFACES + 4u + 8u * i;
        let low = bitcast<vec3f>(vec3u(mod_tiles[at], mod_tiles[at + 1u], mod_tiles[at + 2u]));
        let high = bitcast<vec3f>(vec3u(mod_tiles[at + 3u], mod_tiles[at + 4u], mod_tiles[at + 5u]));
        let kind = mod_tiles[at + 6u];
        if kind == 1u { continue; }
        let a = (low - origin) * slope;
        let b = (high - origin) * slope;
        let near = min(a, b);
        let far = max(a, b);
        let enter = max(max(near.x, near.y), max(near.z, 0.0));
        let leave = min(min(far.x, far.y), min(far.z, end));
        if enter >= leave { continue; }
        if kind == 0u { return true; }
        if kind == 7u {
            // Scenery and people stand on the ground inside of a kerb.
            if all(to > low + 0.1) && all(to < high - 0.1) { continue; }
            if passes_corner(mod_tiles[at + 7u], low.xy, high.xy,
                (origin + enter * ray).xy, (origin + leave * ray).xy) { continue; }
            return true;
        }
        if kind == 3u {
            // The distance above the rail varies linearly over the part of
            // the ray inside its bounds. Its minimum is at one of the ends.
            let normal = vec3f(-rail_gradient(at), 1.0);
            let start = dot(origin - low, normal) - 8.0;
            let change = dot(ray, normal);
            if start + min(change * enter, change * leave) < 0.0 { return true; }
            continue;
        }
        let sum = (low.x + low.y + high.x + high.y) / 2.0;
        let t = (sum - origin.x - origin.y) / select(ray.x + ray.y, 1e-5, abs(ray.x + ray.y) < 1e-5);
        // Fences stand at the smaller bound across their length. Plants use the
        // same plane as a card. Only the visible pixels owned by this mesh cast shadows.
        if kind == 4u || kind == 5u {
            let along_x = high.x - low.x > high.y - low.y;
            let crossing = select(t, select(a.x, a.y, along_x), kind == 4u);
            if crossing >= enter && crossing <= leave && crossing > 0.0 && crossing < end {
                let word = surface_word(world_pixel(origin + crossing * ray));
                if (word >> 19u) == i && ((word >> 16u) & 7u) >= 2u { return true; }
            }
        } else if t > enter && t < leave { return true; }
    }
    return false;
}

// Whether an actor is drawn at an offset in pixels from where it stands. The
// mask is its number from Lua. Zero is nobody.
fn actor_mask(mask: u32, offset: vec2i) -> bool {
    let q = offset + MASK_FOOT;
    if mask == 0u || any(q < vec2i(0)) || any(q >= vec2i(MASK)) { return false; }
    let bit = u32(q.y * MASK + q.x);
    let word = mod_tiles[actor_words(mask) + 1u + (bit >> 5u)];
    return ((word >> (bit & 31u)) & 1u) != 0u;
}
fn actor_words(mask: u32) -> u32 { return MASKS + (mask - 1u) * u32(1 + MASK * MASK / 32); }
// The lowest row in which it is drawn, to mirror it there.
fn actor_lowest(mask: u32) -> i32 {
    if mask == 0u { return 0; }
    return bitcast<i32>(mod_tiles[actor_words(mask)]);
}
// Whether the picture of an actor is between two points. It stands upright
// like a stencil, turned to the light at `origin`, and only its drawn pixels
// block. Leave out the actor that `to` is on.
fn actor_blocks(origin: vec3f, to: vec3f, stands: vec3f, mask: u32) -> bool {
    let away = stands.xy - origin.xy;
    let far = length(away);
    let ray = to - origin;
    let toward = dot(ray.xy, away) / max(far, 0.001);
    // It has to cross the picture before it arrives.
    if far < 0.5 || toward <= far { return false; }
    let at = origin + ray * far / toward - stands;
    // A step to the right for the viewer is 1.41 pixels.
    let across = 1.4142 * dot(at.xy, vec2f(-away.y, away.x)) / far;
    return actor_mask(mask, vec2i(floor(vec2f(across, -at.z))));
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
