// The mesh overlay of the debug menu. `art` holds the colors of the whole map.
// Each actor has a card, an upright rectangle through the point it stands on:
// left, top, right and bottom in map pixels, then that point.
fn shade(p: vec2i, world: vec2f, color: vec3f) -> vec3f {
    let layer = info_at(p).x;
    if layer == 3u { return color; }
    var c = color;
    if layer != SPRITE {
        let q = vec2i(floor(world)) + vec2i(8 * MAP_BORDER, 0);
        if all(q >= vec2i(0)) && all(q < vec2i(textureDimensions(art))) {
            let mesh = textureLoad(art, q, 0);
            c = mix(c, mesh.rgb, mesh.a);
        }
    }
    let tint = vec3f(0.2, 0.95, 1.0);
    for (var i = 0; i < i32(game.params[0].x); i++) {
        let card = game.params[1 + 2 * i];
        let foot = game.params[2 + 2 * i].xy;
        let q = floor(world);
        if any(q < card.xy) || any(q >= card.zw) { continue; }
        let edge = any(q == card.xy) || any(q == card.zw - 1.0);
        let up = foot.y - q.y;
        if edge || up == 0.0 {
            c = tint;
        } else if layer == SPRITE {
            let line = up - 16.0 * floor(up / 16.0) < 1.0;
            c = mix(c, tint, select(0.45, 0.85, line));
        }
    }
    return c;
}
