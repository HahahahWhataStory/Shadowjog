// Stable map-space noise. Only drop births and falling rain depend on time.
fn noise(p: vec2f) -> f32 {
    var q = fract(p.xyx * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Surface response by source tile. Asphalt holds water, grass absorbs it.
fn surface(tile: u32) -> f32 {
    // Asphalt exposed at diagonal kerbs must share the road's mirror plane.
    if tile == 0x171fu || tile == 0x1721u || tile == 0x1725u { return 1.0; }
    if (tile >= 0xf26u && tile <= 0xfadu) || (tile >= 0x6feu && tile <= 0x749u)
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

// A small blur spreads out with distance from the contact point.
const BLUR = array(vec3f(0, 0, 0.36), vec3f(1, 1, 0.16), vec3f(-1, -1, 0.16),
    vec3f(1, -1, 0.16), vec3f(-1, 1, 0.16));
fn blur(i: i32, distance: f32) -> vec2f {
    var taps = BLUR;
    return taps[i].xy * (vec2f(0.65, 0.45) + vec2f(1.0, 0.65) * distance);
}
fn blur_weight(i: i32) -> f32 {
    var taps = BLUR;
    return taps[i].z;
}

// Scenery stands on the ground. Sprites are mirrored one by one below.
fn is_scenery(p: vec2i, world: vec2f) -> bool {
    let kind = world_layer(p);
    return kind != BACKDROP && kind != SPRITE && surface(map_pixel_tile(world, kind)) == 0.0;
}
// Search the map image, including the area above the viewport.
// The pointer, health bar and menus are never drawn into this image.
fn scenery_reflection(p: vec2i, world: vec2f, shift: vec2f) -> vec3f {
    for (var h = 1; h <= 52; h++) {
        let up = vec2i(0, -h);
        if world_layer(p + up) == BACKDROP {
            if -i32(game.params[1].z) == 0x63 && alley_floor(world_point(world + vec2f(up), ROAD).xy) { continue; }
            break;
        }
        if is_scenery(p + up, world + vec2f(up)) {
            // Mirror around the half-pixel boundary between the object and ground.
            let fade = smoothstep(4.0, 52.0, f32(h));
            var sum = vec3f(0.0);
            for (var i = 0; i < 5; i++) {
                let offset = vec2i(floor(vec2f(0.0, f32(1 - 2 * h)) + shift + blur(i, fade) + 0.5));
                // Leave out the ground and people behind the object.
                if is_scenery(p + offset, world + vec2f(offset)) {
                    sum += blur_weight(i) * world_color(vec2f(p + offset));
                }
            }
            return sum * (1.0 - fade);
        }
    }
    return vec3f(0.0);
}
// The drawn pixels of the nearest actor that is mirrored here, and how much
// they hide of the scenery. Each is turned over at its lowest row.
fn actor_reflection(p: vec2i, world: vec2f, shift: vec2f) -> vec4f {
    var best = vec4f(0.0);
    var nearest = 1e6;
    let first = first_actor();
    for (var n = first; n < first + u32(game.params[1].w); n++) {
        let actor = game.params[n];
        let mask = u32(abs(actor.w));
        let d = vec2i(floor(world) - floor(world_pixel(actor.xyz)));
        let below = d.y - actor_lowest(mask);
        if below < 1 || below > 52 || abs(d.x) > 56 || actor.x + actor.y >= nearest { continue; }
        let fade = smoothstep(4.0, 52.0, f32(below));
        var sum = vec4f(0.0);
        for (var i = 0; i < 5; i++) {
            let offset = vec2i(floor(vec2f(0.0, f32(1 - 2 * below)) + shift + blur(i, fade) + 0.5));
            // Scenery may hide a part of it.
            if actor_mask(mask, d + offset) && world_layer(p + offset) == SPRITE {
                sum += blur_weight(i) * vec4f(world_color(vec2f(p + offset)), 1.0);
            }
        }
        if sum.a > 0.0 {
            nearest = actor.x + actor.y;
            best = vec4f(sum.rgb * (1.0 - fade), sum.a);
        }
    }
    return best;
}
fn reflection(p: vec2i, world: vec2f, shift: vec2f) -> vec3f {
    let actor = actor_reflection(p, world, shift);
    return scenery_reflection(p, world, shift) * (1.0 - actor.a) + actor.rgb;
}

// The streets are at this height.
const ROAD = 64.0;
const LAMP_RANGE = 210.0;
const LAMP_POWER = 2.4;

// The picture of the car comes from the game. It has eight cells, one for each
// direction, and stands at (64, 96) in them. A box behind it has its shape.
const CELL = 128;
const CAR = vec3f(22, 10, 15);

struct Hit {
    found: bool,
    at: vec3f,
    normal: vec3f,
    color: vec3f,
}
fn has_car() -> bool { return game.params[1].z > 0.0; }
fn car_row() -> vec4f { return game.params[u32(game.params[1].z)]; }

// The nearest of the four directions that it is drawn in.
fn car_facing() -> i32 {
    let d = car_row().zw;
    if abs(d.y) >= abs(d.x) { return select(4, 0, d.y > 0.0); }
    return select(6, 2, d.x > 0.0);
}
// Both lamp positions and their beams turn on the sprite's frame change.
fn car_forward() -> vec2f {
    switch car_facing() {
        case 0: { return vec2f(0, 1); }
        case 2: { return vec2f(1, 0); }
        case 4: { return vec2f(0, -1); }
        default: { return vec2f(-1, 0); }
    }
}
fn car_box() -> vec3f {
    let along_x = (car_facing() & 2) != 0;
    return vec3f(select(CAR.yx, CAR.xy, along_x), CAR.z);
}
fn car_color(world: vec2f) -> vec4f {
    // Its wheels are four pixels below the point it stands on.
    let foot = floor(world_pixel(vec3f(car_row().xy, ROAD + 4.0)) + 0.5);
    let q = vec2i(floor(world) - foot) + vec2i(64, 96);
    if any(q < vec2i(0)) || any(q >= vec2i(CELL)) { return vec4f(0.0); }
    return textureLoad(art, q + vec2i(CELL * car_facing(), 0), 0);
}
// Where a line enters and leaves the box. It misses if it leaves first.
fn car_span(origin: vec3f, ray: vec3f, size: vec3f) -> vec2f {
    let center = vec3f(car_row().xy, ROAD);
    let slope = 1.0 / select(ray, vec3f(1e-5), abs(ray) < vec3f(1e-5));
    let a = (center - vec3f(size.xy, 0.0) - origin) * slope;
    let b = (center + size - origin) * slope;
    let near = min(a, b);
    let far = max(a, b);
    return vec2f(max(max(near.x, near.y), near.z), min(min(far.x, far.y), far.z));
}
// The point of the car at a pixel of the map.
fn car_at(world: vec2f) -> Hit {
    let color = car_color(world);
    if color.a < 0.5 { return Hit(); }
    let size = car_box();
    let origin = world_point(floor(world) + 0.5, 200.0);
    let ray = vec3f(1.0, 1.0, -1.0);
    let span = car_span(origin, ray, size);
    if span.x >= span.y {
        // The picture is a little larger than the box. Take a card through
        // the middle there, but nothing below the road.
        let car = car_row();
        let z = 768.0 - floor(world.y) - 0.5 - (car.x + car.y) / 2.0;
        let at = world_point(floor(world) + 0.5, max(z, ROAD + 1.0));
        return Hit(true, at, vec3f(-0.7071, -0.7071, 0.0), color.rgb);
    }
    let at = origin + span.x * ray;
    let d = at - vec3f(car_row().xy, ROAD);
    var normal = vec3f(0.0, 0.0, 1.0);
    if d.z < size.z - 0.01 {
        normal = select(vec3f(0, -1, 0), vec3f(-1, 0, 0), d.x + size.x < d.y + size.y);
    }
    return Hit(true, at, normal, color.rgb);
}
// The car as wet ground shows it, with its transparency.
fn car_image(ground: vec3f) -> vec4f {
    let ray = vec3f(1.0);
    let span = car_span(ground, ray, car_box() + vec3f(0.0, 0.0, 8.0));
    if span.x >= span.y || span.y < 0.0 { return vec4f(0.0); }
    return car_color(world_pixel(ground + max(span.x, 0.0) * ray));
}
// Light passes beside the picture of the car, even within its box.
fn car_blocks(origin: vec3f, to: vec3f) -> bool {
    if !has_car() || lit_car { return false; }
    let ray = to - origin;
    let span = car_span(origin, ray, car_box() + vec3f(0.0, 0.0, 8.0));
    let enter = max(span.x, 0.0);
    let leave = min(span.y, 1.0);
    if enter >= leave { return false; }
    for (var i = 0.5; i < 12.0; i += 1.0) {
        let at = origin + mix(enter, leave, i / 12.0) * ray;
        if car_color(world_pixel(at)).a > 0.5 { return true; }
    }
    return false;
}
fn first_actor() -> u32 { return 2u + u32(game.params[1].x) + u32(has_car()); }

// What the pixel belongs to, which does not shade itself. An actor has its
// row, and everything else has zero.
var<private> lit_actor: u32;
var<private> lit_car: bool;

// The row of the nearest actor that is drawn at a pixel, or zero.
fn actor_at(world: vec2f) -> u32 {
    var best = 0u;
    var nearest = 1e6;
    var close = 0u;
    var closest = 1e6;
    let first = first_actor();
    for (var i = first; i < first + u32(game.params[1].w); i++) {
        let actor = game.params[i];
        let depth = actor.x + actor.y;
        let d = floor(world) - floor(world_pixel(actor.xyz));
        if depth < nearest && actor_mask(u32(abs(actor.w)), vec2i(d)) {
            nearest = depth;
            best = i;
        }
        // Things that people hold or throw may be actors without a row.
        if actor.w > 0.0 && abs(d.x) < 12.0 && d.y > -40.0 && d.y < 9.0 && depth < closest {
            closest = depth;
            close = i;
        }
    }
    return select(close, best, best > 0u);
}
fn anyone_blocks(origin: vec3f, to: vec3f) -> bool {
    let first = first_actor();
    for (var i = first; i < first + u32(game.params[1].w); i++) {
        let actor = game.params[i];
        if actor.w > 0.0 && i != lit_actor && actor_blocks(origin, to, actor.xyz, u32(actor.w)) { return true; }
    }
    return false;
}

// Light of both lamps on a surface. Wet ground also mirrors them to the viewer.
fn headlights(at: vec3f, normal: vec3f, wet: f32) -> f32 {
    let car = car_row();
    let ahead = car_forward();
    let side = vec2f(-ahead.y, ahead.x);
    let beam = normalize(vec3f(ahead, -0.12));
    var light = 0.0;
    for (var s = -1.0; s < 2.0; s += 2.0) {
        let origin = vec3f(car.xy + 24.0 * ahead + 7.0 * s * side, ROAD + 7.0);
        let ray = at - origin;
        let far = length(ray);
        let dir = ray / max(far, 1.0);
        let cone = smoothstep(0.74, 0.98, dot(dir, beam));
        let facing = -dot(dir, normal);
        if far > 300.0 || cone <= 0.0 || facing <= 0.0 { continue; }
        if mesh_blocks(origin, at) || anyone_blocks(origin, at) { continue; }
        let shine = pow(max(dot(normal, normalize(vec3f(-0.577, -0.577, 0.577) - dir)), 0.0), 24.0);
        let fade = (1.0 - far / 300.0) / (1.0 + far * far / 12000.0);
        light += cone * fade * (0.30 + 0.70 * facing + 1.2 * wet * shine);
    }
    // Keep the detail of a wall right in front of the lamps.
    return light / (1.0 + 0.55 * light);
}
// The glare of lamps that point at the viewer.
fn glare(world: vec2f, behind: f32) -> f32 {
    let car = car_row();
    let ahead = car_forward();
    let toward = -dot(ahead, vec2f(0.7071));
    if toward <= 0.0 { return 0.0; }
    // The lamps are where they are in the picture.
    var sum = 0.0;
    for (var s = -1.0; s < 2.0; s += 2.0) {
        let at = vec3f(car.xy + 22.0 * ahead + 8.0 * s * ahead.yx, ROAD + 2.0);
        if at.x + at.y < behind + 12.0 { sum += exp(-0.16 * distance(world, world_pixel(at))); }
    }
    return toward * sum;
}

// A streetlight. It is at the bulb, with the height of the ground in w. Returns
// the light on the surface, then the glow of the bulb and its image on wet ground.
fn lamp(world: vec2f, light: vec4f, at: Surface, wet: f32, shift: f32, grain: f32) -> vec2f {
    let bulb = world - world_pixel(light.xyz);
    let foot = world - world_pixel(vec3f(light.xy, light.w));
    // Things in front of the bulb hide its glow.
    let hidden = at.face >= 2u && at.position.x + at.position.y < light.x + light.y - 16.0;
    let halo = select(exp(-length(bulb) * 0.12), 0.0, hidden);
    let dx = foot.x + shift;
    let streak = exp(-abs(dx) * 0.20 - abs(foot.y) * 0.018)
        * smoothstep(0.0, 9.0, foot.y) * grain * wet;
    let glow = halo * 0.95 + streak * 1.65;

    // Light leaves below the head of the lamp, and mostly downward.
    let origin = light.xyz - vec3f(0.0, 0.0, 10.0);
    let known = at.face >= 2u;
    let to = select(world_point(floor(world) + 0.5, light.w), at.position, known);
    let ray = to - origin;
    let far = length(ray);
    if far > LAMP_RANGE { return vec2f(0.0, glow); }
    let dir = ray / max(far, 1.0);
    var facing = -dot(dir, select(vec3f(0.0, 0.0, 1.0), at.normal, known));
    // People and the like are round.
    if at.face == 5u { facing = 0.35 + 0.65 * max(facing, 0.0); }
    let reach = 1.0 - far / LAMP_RANGE;
    let strength = facing * smoothstep(-0.30, 0.45, -dir.z) * reach * reach / (1.0 + far * far / 5000.0);
    if strength <= 0.002 { return vec2f(0.0, glow); }
    // Its own post is right beside the bulb, and would hide half of the street.
    let clear = origin + ray * min(12.0 / max(length(ray.xy), 12.0), 1.0);
    if known && (mesh_blocks(clear, to) || car_blocks(origin, to) || anyone_blocks(origin, to)) {
        return vec2f(0.0, glow);
    }
    return vec2f(strength, glow);
}

// Look through the moving cone at its closest point to this camera ray.
// Stop at the visible surface so the beam stays behind foreground actors.
fn haze(ray: vec3f, aim: vec3f) -> f32 {
    let eye = vec3f(-1, -1, 1);
    let tangent = eye - aim * dot(eye, aim);
    let t = max(0.0, -dot(ray, tangent) / max(0.001, dot(tangent, tangent)));
    let q = ray + eye * t;
    let h = dot(q, aim);
    let radius = 2.0 + 0.41 * h;
    let density = 1.0 - smoothstep(0.1, 1.0, length(q - h * aim) / max(radius, 1.0));
    return density * smoothstep(0.0, 6.0, h) * (1.0 - smoothstep(28.0, 82.0, h));
}

// Fixed fixtures and swivelling spots use the same occluders as streetlights.
// The cone pivots about the hanging fixture, including on actors above the floor.
fn fixture(light: vec4f, world: vec2f, at: Surface, color: vec3f, wet: f32) -> vec3f {
    let kind = i32(-light.w);
    var colors = array(vec3f(1.0, 0.77, 0.54), vec3f(0.69, 0.87, 1.0), vec3f(1.0, 0.72, 0.38),
        vec3f(1.0, 0.18, 0.24), vec3f(0.36, 0.75, 1.0), vec3f(0.20, 0.50, 1.0),
        vec3f(1.0, 0.19, 0.53), vec3f(0.52, 0.32, 1.0), vec3f(1.0, 0.66, 0.32), vec3f(0.54, 0.65, 1.0), vec3f(1.0, 0.47, 0.16));
    let tint = colors[kind - 1];
    let spot = kind >= 6 && kind <= 8;
    let stage = kind == 10;
    let ceiling = kind <= 2 || stage;
    let known = at.face >= 2u;
    let to = select(world_point(world + 0.5, ROAD), at.position, known);
    let ray = to - light.xyz;
    let far = length(ray);
    let radius = select(select(95.0, 67.0, kind == 3 || kind == 11), 145.0, ceiling || spot);
    if far >= radius && !spot { return vec3f(0.0); }
    let dir = ray / max(1.0, far);
    let bulb = world - world_pixel(light.xyz);
    var glow = 0.0;
    if !ceiling && (spot || !known || ray.x + ray.y >= -12.0) {
        glow = 0.67 * exp(-length(bulb) * 0.16);
    }
    var facing = max(0.0, -dot(dir, select(vec3f(0, 0, 1), at.normal, known)));
    if at.face == 5u { facing = 0.52 + 0.48 * facing; }
    var strength = facing * (1.0 - smoothstep(0.0, radius, far));
    if spot {
        let phase = dot(light.xy, vec2f(0.083, 0.031));
        let aim = normalize(vec3f(0.82 * sin(1.17 * frame.time + phase),
            0.68 * cos(0.91 * frame.time + 1.7 * phase), -1.0));
        glow += 0.15 * haze(ray, aim);
        strength *= 2.8 * smoothstep(0.82, 0.96, dot(aim, dir));
    }
    if stage {
        let axis = normalize(vec3f(0.20 * sin(frame.time + light.x), 0.22, -1.0));
        glow += 0.12 * haze(ray, axis);
        strength *= 1.38 * smoothstep(0.68, 0.93, dot(axis, dir));
    }
    if kind == 11 { strength *= 0.62; }
    if strength < 0.004 { return tint * glow; }
    // Clear the fixture's own housing before testing the ray.
    let start = light.xyz + dir * min(8.0, far);
    if mesh_blocks(start, to) || anyone_blocks(light.xyz, to) || car_blocks(light.xyz, to) {
        return tint * glow;
    }
    let shine = exp(-abs(bulb.x) * 0.17) * wet * smoothstep(15.0, 50.0, bulb.y);
    return tint * (glow + strength * (0.075 + 1.18 * color + 0.65 * shine));
}

// The original Cage has only isolated circles of checkerboard. Fill the
// missing floor inside the walls, matching the same grid through every pool.
fn cage_floor(q: vec2f) -> bool {
    let hall = all(q >= vec2f(280, 328)) && all(q < vec2f(608, 648));
    let entry = all(q >= vec2f(424, 136)) && all(q < vec2f(464, 328));
    return hall || entry;
}
fn checker(q: vec2f) -> vec3f {
    let cell = vec2i(floor(q / 8.0));
    let dark = ((cell.x + cell.y) & 1) == 0;
    let line = min(fract(q.x / 8.0), fract(q.y / 8.0)) < 0.06;
    return vec3f(select(0.39, 0.22, dark) * select(1.0, 0.78, line));
}

// The alley also has gaps between its painted pools. Its two legs meet
// below the corner of the brick wall.
fn alley_floor(q: vec2f) -> bool {
    return all(q >= vec2f(280, 216)) && all(q < vec2f(608, 668))
        && (q.x < 380.0 || q.y < 324.0);
}

// The same isometric joints run through the painted and missing parts of
// the pavement. Brick courses use the wall's local height, even at the bend.
fn alley_material(at: Surface) -> vec3f {
    let q = at.position;
    if at.face == 2u {
        let grain = noise(floor(world_pixel(q)));
        if q.x < 344.0 || q.y < 288.0 { return vec3f(0.084 + 0.032 * grain); }
        let slab = q.xy / 16.0;
        let edge = min(fract(slab.x), fract(slab.y));
        let paver = 0.31 + 0.07 * noise(floor(slab)) + 0.06 * grain;
        return vec3f(0.95, 0.92, 1.0) * paver * select(1.0, 0.55, edge < 0.07);
    }
    let h = q.z - ROAD;
    let row = floor(h / 4.0);
    let brick = vec2f((q.x + q.y) / 10.0 + 0.5 * (row % 2.0), h / 4.0);
    let joint = fract(brick.x) < 0.1 || fract(brick.y) < 0.22;
    let tone = select(0.62 + 0.38 * noise(floor(brick)), 0.36, joint);
    return select(vec3f(0.36, 0.24, 0.18), vec3f(0.52, 0.47, 0.45), h < 10.0) * tone;
}

fn shade(p: vec2i, world: vec2f, original: vec3f) -> vec3f {
    let sky = game.params[0];
    let layer = info_at(p);
    if layer.x == 3u { return original; }
    // A car row is positive. Only rooms and the alley pass a negative map ID.
    let room = -i32(game.params[1].z);
    let alley = room == 0x63;
    let inside = room > 0 && !alley;
    let club = room == 0x56;
    let floor_at = world_point(world + 0.5, ROAD);
    let tile = map_pixel_tile(world, layer.x);
    let empty = layer.x == BACKDROP;
    let lines = tile >= 0xbb9u && tile <= 0xbd5u;
    let dance = club && cage_floor(floor_at.xy) && (empty || lines || (tile >= 0x12eau && tile <= 0x1311u));
    let masonry = (tile >= 0x6f4u && tile <= 0x749u) || (tile >= 0x7d2u && tile <= 0x7efu)
        || (tile >= 0x8e2u && tile <= 0x8feu);
    let rebuild = alley && (empty || masonry);
    let road = rebuild && alley_floor(floor_at.xy);
    // The inside walls meet at (380, 324). Above the floor, solve for
    // the height on the first wall intersected by the viewing ray.
    let rise = min(floor_at.x - 380.0, floor_at.y - 324.0);
    let wall = rebuild && rise >= 0.0 && rise < 49.0 &&
        alley_floor(floor_at.xy - (rise + 0.01));
    if empty && !dance && !road && !wall { return original; }
    var color = original;
    var surface_at = Surface();
    var car = Hit();
    // The pointer and health bar are not in the scene.
    if has_car() || game.params[1].x > 0.0 {
        surface_at = map_surface(world);
        if layer.x == SPRITE {
            lit_actor = actor_at(world);
            if lit_actor == 0u { return original; }
            let actor = game.params[lit_actor];
            // Negative masks share the backing surface and its shadow.
            if actor.w > 0.0 {
                let z = 768.0 - floor(world.y) - 0.5 - (actor.x + actor.y) / 2.0;
                surface_at = Surface(5u, vec3f(-0.7071, -0.7071, 0.0), world_point(floor(world) + 0.5, z));
            }
        }
    }
    if dance || road {
        surface_at = Surface(2u, vec3f(0, 0, 1), floor_at);
        color = select(alley_material(surface_at), checker(floor_at.xy), dance);
    } else if wall {
        let left = floor_at.y - 324.0 <= floor_at.x - 380.0;
        surface_at = Surface(select(3u, 4u, left), select(vec3f(-1, 0, 0), vec3f(0,-1, 0), left),
            world_point(world + 0.5, ROAD + rise));
        color = alley_material(surface_at);
    }
    if inside {
        var ambient = vec3f(0.40, 0.42, 0.51);
        if club {
            ambient = vec3f(0.16, 0.18, 0.32);
            if layer.x == SPRITE { ambient = vec3f(0.52, 0.53, 0.73); }
        }
        if room == 0x62 { ambient = vec3f(0.34, 0.22, 0.30); }
        if room >= 0x5e && room <= 0x61 { ambient = vec3f(0.24, 0.27, 0.40); }
        var lit = color * ambient;
        for (var i = 0; i < i32(game.params[1].x); i++) {
            lit += fixture(game.params[2 + i], world, surface_at, color, 0.0);
        }
        return lit / (1.0 + 0.48 * max(lit - 0.64, vec3f(0.0)));
    }
    if has_car() {
        car = car_at(world);
        let behind = surface_at.position.x + surface_at.position.y;
        if car.found && (surface_at.face < 2u || car.at.x + car.at.y < behind) {
            color = car.color;
            surface_at = Surface(5u, car.normal, car.at);
            lit_actor = 0u;
            lit_car = true;
        } else {
            car.found = false;
        }
    }
    let night = vec3f(0.40, 0.49, 0.76);
    let sun = mix(night, vec3f(1.0), sky.x) + vec3f(0.27, 0.08, -0.07) * sky.y;
    var c = color * sun * (1.0 - 0.18 * sky.z);
    let multiplier = game.params[1].y;
    let pavement = select(1.0, 0.74, floor_at.x >= 344.0 && floor_at.y >= 288.0);
    let material = select(select(surface(tile), pavement, road), 0.0, wall);
    var wet = select(material * sky.w, 0.0, car.found);
    var shift = vec2f(0.0);
    let grain = noise(floor(world * vec2f(0.24, 1.0)));
    if wet > 0.0 {
        wet *= 0.32 + 0.68 * smoothstep(0.12, 0.89, pooling(world) + sky.w * 0.22);
        let n = ripple_normal(world, sky.z);
        shift = vec2f((grain - 0.5) * 5.0, 0.0) + n.xy * vec2f(14.0, 8.0);
        var mirrored = vec3f(0.0);
        if multiplier > 0.0 {
            mirrored = multiplier * reflection(p, world, shift);
            if has_car() && surface_at.face == 2u {
                let image = car_image(surface_at.position + vec3f(-shift.x, shift.x, 0.0) * 0.5);
                mirrored = mix(mirrored, multiplier * image.rgb, image.a);
            }
        }
        let sheen = vec3f(0.40, 0.59, 0.95) * (0.046 + 0.027 * grain + 0.48 * max(0.0, n.y - n.x) + 0.35 * (1.0 - n.z));
        c = c * (1.0 - wet * 0.32) + wet * (sheen + mirrored * sun * 0.68);
    }
    var light = vec2f(0.0);
    for (var i = 0; i < i32(game.params[1].x); i++) {
        let point = game.params[2 + i];
        if point.w < 0.0 {
            c += (1.0 - sky.x) * fixture(point, world, surface_at, color, wet * multiplier);
        } else {
            light += lamp(world, point, surface_at, wet * multiplier, shift.x, mix(0.5, grain, 0.68));
        }
    }
    // Keep the detail of a wall right beside a lamp.
    light.x *= LAMP_POWER / (1.0 + 0.5 * LAMP_POWER * light.x);
    c += vec3f(1.0, 0.76, 0.50) * (1.0 - sky.x)
        * (light.x * (0.16 + 1.5 * color) + light.y * (0.45 + color));
    if has_car() {
        let row = car_row();
        let dark = 1.0 - 0.88 * sky.x;
        if surface_at.face >= 2u && !car.found {
            if surface_at.face == 2u && abs(surface_at.position.z - ROAD) < 1.0 {
                // The ground under and around the car gets less light.
                let q = abs(surface_at.position.xy - row.xy) - car_box().xy + 2.0;
                c *= 0.45 + 0.55 * smoothstep(0.0, 9.0, length(max(q, vec2f(0.0))));
            }
            let beam = headlights(surface_at.position, surface_at.normal, wet);
            c += vec3f(1.0, 0.92, 0.72) * beam * dark * (0.24 + 1.6 * color);
        }
        if surface_at.face >= 2u {
            let behind = surface_at.position.x + surface_at.position.y;
            c += vec3f(1.0, 0.92, 0.72) * 0.55 * dark * glare(world, behind);
        }
    }
    let falling = vec2f(world.x + world.y * 0.18, world.y - 133.0 * frame.time);
    let cell = floor(falling / vec2f(1.0, 8.0));
    if noise(cell) < sky.z * 0.038 && fract(falling.y / 8.0) < 0.42 {
        c += vec3f(0.10, 0.14, 0.20) * noise(cell + 7.0) * sky.z;
    }
    return c;
}
