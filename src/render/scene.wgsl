// Draws the game's picture from its tiles, sprites, palettes and the settings of
// each row. The records are those of picture.rs.
struct Row {
    display: u32,
    maps: u32,
    tiles: u32,
    scroll: array<u32, 4>,
    window: u32,
    edges: u32,
    logic: u32,
    screens: u32,
    blend_color: u32,
}
@group(0) @binding(0) var<storage, read> rows: array<Row>;
@group(0) @binding(1) var<storage, read> assets: array<u32>;
@group(0) @binding(2) var<storage, read> palettes: array<u32>;
// The scene map overrides the current non-map treatment (renderer::Sides).
const BLACK_BARS = 0u;
const SCENE_MAP = 1u;
const LOGO_CARD = 2u;
const TITLE = 3u;
struct Wide {
    margin: i32,
    sides: u32,
    camera: vec2i,
    cells: array<u32>,
}
@group(0) @binding(3) var<storage, read> wide: Wide;
@group(1) @binding(0) var sprite_layer: texture_2d<u32>;

fn byte(v: u32, i: u32) -> u32 {
    return extractBits(v, 8u * i, 8u);
}
fn half(address: u32) -> u32 {
    let a = address & 0xffffu;
    return extractBits(assets[a >> 2u], 8u * (a & 2u), 16u);
}
// Map words are followed by two sheets of decoded 8x8 indexed tiles.
fn tile_pixel(row: u32, pairs: u32, x: u32) -> u32 {
    let a = row & 65535u;
    let sheet = select(196608u, 65536u, pairs == 2u);
    let at = sheet + (a / (16u * pairs)) * 64u + (a & 14u) * 4u + x;
    return byte(assets[at >> 2u], at & 3u);
}

// Sprites. The depth test keeps the first one in the list.
struct Sprite {
    @location(0) position: vec2i,
    // Size, look, rank and shader.
    @location(1) source: vec4u,
}
struct SpritePoint {
    @builtin(position) position: vec4f,
    @location(0) inside: vec2f,
    @location(1) @interpolate(flat) source: vec3u,
}
@vertex
fn sprite_corner(@builtin(vertex_index) i: u32, s: Sprite) -> SpritePoint {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u)) * f32(s.source.x);
    let middle = vec2f(128.0 + f32(wide.margin), 112.0 + 0.5 * f32(EXTRA_ROWS));
    let p = (vec2f(s.position) + vec2f(f32(wide.margin), 0.0) + corner) / middle - 1.0;
    var out: SpritePoint;
    out.position = vec4f(p.x, -p.y, (f32(s.source.z) + 0.5) / 32768.0, 1.0);
    out.inside = corner;
    out.source = s.source.xyw;
    return out;
}
@fragment
fn sprite_pixel(in: SpritePoint) -> @location(0) u32 {
    let look = in.source.y;
    var p = vec2u(in.inside);
    if (look & 0x4000u) != 0u {
        p.x = in.source.x - 1u - p.x;
    }
    if (look & 0x8000u) != 0u {
        p.y = in.source.x - 1u - p.y;
    }
    // Sixteen tiles make a row, and neither wraps into the next.
    let tile = (look & 0x100u) | ((look + p.y / 8u * 16u) & 0xf0u) | ((look + p.x / 8u) & 15u);
    let start = extractBits(look, 16u, 3u) * 0x4000u;
    let gap = (tile >> 8u) * extractBits(look, 19u, 2u) * 0x2000u;
    let row = start + gap + 32u * tile + 2u * (p.y & 7u);
    let color = tile_pixel(row, 2u, p.x & 7u);
    if color == 0u {
        discard;
    }
    let priority = extractBits(look, 12u, 2u);
    return (in.source.z << 16u) | 0x8000u | priority << 8u | (128u + 16u * extractBits(look, 9u, 3u) + color);
}

// Backgrounds, windows and color math.
const BACKDROP = 5u;
var<private> line: Row;

fn background(i: u32, pairs: u32, x: u32) -> u32 {
    let large = extractBits(line.display, 20u + i, 1u);
    let shift = 3u + large;
    let p = vec2u(x + (line.scroll[i] & 0xffffu), line.scroll[i] >> 16u);
    let map = byte(line.maps, i);
    let broad = map & 1u;
    let screen = (p >> vec2u(shift + 5u)) & vec2u(broad, map >> 1u & 1u);
    let cell = (p >> vec2u(shift)) & vec2u(31u);
    let entry = half((map >> 2u) * 2048u
        + (screen.x + screen.y * (1u + broad)) * 2048u + 2u * (cell.x + 32u * cell.y));
    return cell_pixel(i, pairs, entry, p, large);
}
/// The same for a layer of the scene's map, at any distance from the screen.
fn map_pixel(i: u32, x: i32, y: i32) -> u32 {
    let p = wide.camera + vec2i(x + BORDER, y + 1);
    let cell = p >> vec2u(3u);
    let columns = 96 + 2 * (BORDER / 8);
    if any(p < vec2i(0)) || cell.x >= columns || cell.y >= 64 {
        return 0u;
    }
    let at = i * u32(columns * 64) + u32(64 * cell.x + cell.y);
    return cell_pixel(i, 2u, extractBits(wide.cells[at / 2u], 16u * (at & 1u), 16u), vec2u(p), 0u);
}
/// Text and windows. The game has a frame around its screen: the outer cells on
/// all sides, where no window can be. In a wide picture it goes to the edges.
fn text_pixel(x: i32) -> u32 {
    let margin = wide.margin;
    if margin == 0 || wide.sides != SCENE_MAP {
        return background(2u, 1u, u32(x));
    }
    if x < 8 - margin {
        return background(2u, 1u, u32(x + margin));
    }
    if x >= 248 + margin {
        return background(2u, 1u, u32(x - margin));
    }
    if x >= 8 && x < 248 {
        return background(2u, 1u, u32(x));
    }
    let row = (line.scroll[2] >> 19u) & 31u;
    if row == 0u || row >= 27u {
        return background(2u, 1u, 128u + u32(x & 7));
    }
    return 0u;
}
fn cell_pixel(i: u32, pairs: u32, entry: u32, p: vec2u, large: u32) -> u32 {
    let flips = vec2u(entry >> 14u & 1u, entry >> 15u);
    let q = (p & vec2u(7u + 8u * large)) ^ (flips * (7u + 8u * large));
    let tile = ((entry & 1023u) + q.x / 8u + 16u * (q.y / 8u)) & 1023u;
    let row = byte(line.tiles, i) * 8192u + 16u * pairs * tile + 2u * (q.y & 7u);
    let color = tile_pixel(row, pairs, q.x & 7u);
    if color == 0u {
        return 0u;
    }
    let palette = extractBits(entry, 10u, 3u) << (2u * pairs);
    return 0x8000u | extractBits(entry, 13u, 1u) << 8u | ((palette + color) & 255u);
}
fn in_window(selection: u32, logic: u32, x: u32) -> bool {
    let first = (x >= byte(line.edges, 0u) && x <= byte(line.edges, 1u)) != ((selection & 1u) != 0u);
    let second = (x >= byte(line.edges, 2u) && x <= byte(line.edges, 3u)) != ((selection & 4u) != 0u);
    switch selection & 10u {
        case 0u: { return false; }
        case 2u: { return first; }
        case 8u: { return second; }
        default: {}
    }
    switch logic & 3u {
        case 0u: { return first || second; }
        case 1u: { return first && second; }
        case 2u: { return first != second; }
        default: { return first == second; }
    }
}
struct Front {
    kind: u32,
    depth: u32,
    color: u32,
    shader: u32,
}
/// The frontmost of the enabled layers: 0 to 3 are backgrounds, 4 and 6 sprites.
fn front(layers: array<u32, 5>, enabled: u32) -> Front {
    var pixels = layers;
    var depths = array<vec2u, 4>(vec2u(5u, 2u), vec2u(6u, 3u), vec2u(11u, 8u), vec2u(12u, 9u));
    if (line.display >> 16u & 7u) == 1u {
        depths[2] = select(vec2u(12u, 8u), vec2u(11u, 0u), (line.display >> 19u & 1u) != 0u);
    }
    var best = Front(BACKDROP, 15u, 0u, 0u);
    for (var i = 0u; i < 5u; i++) {
        let pixel = pixels[i];
        if pixel == 0u || (enabled >> i & 1u) == 0u {
            continue;
        }
        let priority = pixel >> 8u & 3u;
        var kind = i;
        var depth = 10u - 3u * priority;
        if i < 4u {
            depth = depths[i][priority];
        } else if (pixel & 255u) < 192u {
            kind = 6u;
        }
        if depth < best.depth {
            best = Front(kind, depth, pixel & 255u, pixel >> 16u);
        }
    }
    return best;
}
fn palette_color(i: u32) -> u32 {
    return extractBits(palettes[i / 2u], 16u * (i & 1u), 16u);
}
fn channels(c: u32) -> vec3i {
    return vec3i(vec3u(c, c >> 5u, c >> 10u) & vec3u(31u));
}
// Per-instance material, applied before lighting and screen blending.
fn shade(f: Front) -> vec3i {
    let rgb = channels(palette_color(f.color));
    switch f.shader {
        case 1u: { return vec3i(31); }
        case 2u: { return vec3i((rgb.r * 3 + rgb.g * 6 + rgb.b) / 10); }
        default: { return rgb; }
    }
}
/// Combine the two screens as the settings for blending say.
fn mixed(main: Front, sub: Front, inside: bool) -> vec3f {
    let control = byte(line.logic, 2u);
    // Bit 6 is not a layer, so sprites with the first four palettes never mix.
    let math = byte(line.logic, 3u);
    // Each choice is never, outside or inside the window, always.
    let black = (control >> 6u & select(1u, 2u, inside)) != 0u;
    let blocked = (control >> 4u & select(1u, 2u, inside)) != 0u;
    var color = shade(main);
    if black {
        color = vec3i(0);
    }
    if !blocked && ((math & 63u) >> main.kind & 1u) != 0u {
        let use_screen = (control & 2u) != 0u;
        let empty = sub.kind == BACKDROP;
        var other = channels(line.blend_color);
        if use_screen && !empty {
            other = shade(sub);
        }
        if (math & 128u) != 0u {
            color = max(color - other, vec3i(0));
        } else {
            color += other;
        }
        if (math & 64u) != 0u && !black && !(use_screen && empty) {
            color /= 2;
        }
        color = min(color, vec3i(31));
    }
    let level = i32(line.display & 15u);
    color = select(color * (level + 1) / 16, vec3i(0), level == 0);
    return vec3f(color << vec3u(3u) | color >> vec3u(2u)) / 255.0;
}

@vertex
fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
struct Layers {
    @location(0) scene: vec4f,
    @location(1) backdrop: vec4f,
    @location(2) info: vec4u,
}
@fragment
fn compose(@builtin(position) at: vec4f) -> Layers {
    let column = i32(at.x) - wide.margin;
    let beside = column < 0 || column > 255;
    // Beside the screen, color windows go on as they are at its edge.
    let x = u32(clamp(column, 0, 255));
    line = rows[u32(at.y)];
    if (line.display & 128u) != 0u || (beside && wide.sides == BLACK_BARS) {
        return Layers(vec4f(0.0, 0.0, 0.0, 1.0), vec4f(0.0, 0.0, 0.0, 1.0), vec4u(0u));
    }
    var layers = array<u32, 5>();
    if beside && wide.sides == TITLE {
        // Extend just the circuit board. The logo, sparks and menu stay centered.
        layers[1] = background(1u, 2u, u32(select(-1 - column, 511 - column, column >= 256)));
    } else if (line.display >> 16u & 7u) == 0u {
        for (var i = 0u; i < 4u; i++) {
            let pixel = background(i, 1u, x);
            layers[i] = select(pixel + 32u * i, 0u, pixel == 0u);
        }
    } else {
        // Behind the frame, the game leaves old tiles in the maps.
        if wide.margin > 0 && wide.sides == SCENE_MAP && (column < 8 || column > 247) {
            layers[0] = map_pixel(0u, column, i32(at.y));
            layers[1] = map_pixel(1u, column, i32(at.y));
        } else {
            layers[0] = background(0u, 2u, x);
            layers[1] = background(1u, 2u, x);
        }
        // All layers of the logo cards have blank edges. Continue their live colors.
        layers[2] = text_pixel(select(column, i32(x), wide.sides == LOGO_CARD));
    }
    if !beside || wide.sides == SCENE_MAP {
        layers[4] = textureLoad(sprite_layer, vec2u(at.xy), 0).x;
    }
    var hidden = 0u;
    for (var i = 0u; i < 5u; i++) {
        if in_window(line.window >> (4u * i) & 15u, line.logic >> (2u * i), x) {
            hidden |= 1u << i;
        }
    }
    let inside = in_window(line.window >> 20u & 15u, line.logic >> 10u, x);
    let screens = line.screens;
    let main = byte(screens, 0u) & ~(byte(screens, 2u) & hidden);
    let sub = byte(screens, 1u) & ~(byte(screens, 3u) & hidden);
    let shown = front(layers, main);
    let color = mixed(shown, front(layers, sub), inside);
    let behind = mixed(front(layers, main & 15u), front(layers, sub & 15u), inside);
    var kind = shown.kind + 1u;
    if shown.kind == BACKDROP {
        kind = 0u;
    } else if shown.kind >= 4u {
        kind = 5u;
    }
    return Layers(vec4f(color, 1.0), vec4f(behind, 1.0), vec4u(kind, shown.depth, shown.color, line.display & 15u));
}

// Build an independent reflection source from map cells and actor parts.
// No windows, display masks, menu sprites or pointer enter this image.
// Alpha encodes the layer at the pixel, including above the visible frame.
@fragment
fn compose_world(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let x = i32(at.x) - wide.margin;
    let y = i32(at.y) - EXTRA_ROWS;
    line = rows[u32(max(0, y))];
    var layers = array<u32, 5>();
    layers[0] = map_pixel(0u, x, y);
    layers[1] = map_pixel(1u, x, y);
    layers[4] = textureLoad(sprite_layer, vec2i(at.xy), 0).x;
    let shown = front(layers, 19u);
    if shown.kind == BACKDROP { return vec4f(0.0); }
    let kind = min(5u, shown.kind + 1u);
    return vec4f(vec3f(shade(shown)) / 31.0, f32(kind) / 255.0);
}
