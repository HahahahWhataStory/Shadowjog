// Redraws diagonal steps as lines, after Hyllian's xBR.
const TURNS = array<vec2i, 4>(vec2i(1, 0), vec2i(0, 1), vec2i(-1, 0), vec2i(0, -1));

fn distance_of(a: vec3f, b: vec3f) -> f32 {
    let d = a - b;
    let y = dot(d, vec3f(0.299, 0.587, 0.114));
    return abs(y) + 0.3 * (abs(d.b - y) + abs(d.r - y));
}
/// Checkerboards and meshes with holes of two pixels would turn into mazes.
fn dithered(p: vec2i, middle: vec3f) -> bool {
    let above = scene_at(p + vec2i(0, -1));
    if any(above != scene_at(p + vec2i(0, 1))) || all(above == middle) {
        return false;
    }
    // On the mesh itself, or in one of its holes.
    let mesh = all(scene_at(p + vec2i(0, -2)) == middle) && all(scene_at(p + vec2i(0, 2)) == middle);
    let left = scene_at(p + vec2i(-1, 0));
    let right = scene_at(p + vec2i(1, 0));
    let hole = (all(left == above) || all(scene_at(p + vec2i(-2, 0)) == above))
        && (all(right == above) || all(scene_at(p + vec2i(2, 0)) == above));
    return mesh || hole;
}
@fragment
fn main(in: Input) -> @location(0) vec4f {
    let p = in.uv * SIZE;
    let center = vec2i(floor(p));
    let middle = scene_at(center);
    let soft = 0.5 * SIZE.x / frame.output.x;
    var color = middle;
    if dithered(center, middle) {
        return vec4f(sharp(in.uv), 1.0);
    }
    // The same rule for each corner. x and y point towards it.
    for (var i = 0; i < 4; i++) {
        let x = TURNS[i];
        let y = vec2i(-x.y, x.x);
        let right = scene_at(center + x);
        let below = scene_at(center + y);
        if all(middle == right) || all(middle == below) {
            continue;
        }
        let corner = scene_at(center + x + y);
        let above_right = scene_at(center + x - y);
        let below_left = scene_at(center + y - x);
        let along = distance_of(middle, above_right) + distance_of(middle, below_left)
            + distance_of(corner, scene_at(center + 2 * x))
            + distance_of(corner, scene_at(center + 2 * y)) + 4.0 * distance_of(right, below);
        let across = distance_of(below, scene_at(center - x))
            + distance_of(below, scene_at(center + 2 * y + x))
            + distance_of(right, scene_at(center + 2 * x + y))
            + distance_of(right, scene_at(center - y)) + 4.0 * distance_of(middle, corner);
        if along >= across {
            continue;
        }
        let f = fract(p) - 0.5;
        let at = vec2f(dot(f, vec2f(x)), dot(f, vec2f(y)));
        // Steeper and flatter lines reach further into the pixel.
        let flat_line = distance_of(right, below_left);
        let steep_line = distance_of(below, above_right);
        var inside = at.x + at.y - 0.5;
        if 2.0 * flat_line <= steep_line && any(middle != below_left) {
            inside = max(inside, 0.5 * at.x + at.y - 0.25);
        }
        if 2.0 * steep_line <= flat_line && any(middle != above_right) {
            inside = max(inside, at.x + 0.5 * at.y - 0.25);
        }
        let other = select(below, right, distance_of(middle, right) <= distance_of(middle, below));
        color = mix(color, other, smoothstep(-soft, soft, inside));
    }
    return vec4f(color, 1.0);
}
