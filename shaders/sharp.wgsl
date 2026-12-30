// Square pixels with clean edges at any window size.
@fragment
fn main(in: Input) -> @location(0) vec4f {
    return vec4f(sharp(in.uv), 1.0);
}
