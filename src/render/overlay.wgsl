// A menu of the port, over the finished picture. The viewport is where it goes.
@group(0) @binding(0) var image: texture_2d<f32>;

struct Point {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}
@vertex
fn corner(@builtin(vertex_index) i: u32) -> Point {
    let uv = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0;
    return Point(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
@fragment
fn pixel(in: Point) -> @location(0) vec4f {
    return textureLoad(image, vec2u(in.uv * vec2f(textureDimensions(image))), 0);
}
