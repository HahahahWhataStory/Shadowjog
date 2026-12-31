# Shaders

The game draws its picture on the graphics card and then runs one of these effects over it. F3 opens a menu to choose one. `--shader=crt` starts with one.

| Effect | What it does |
|---|---|
| sharp | Square pixels with clean edges at any window size. The default |
| smooth | Redraws diagonal steps as lines |
| crt | A curved tube with scan lines, a slot mask and glow |
| lights | Glow around bright colors, and soft shadows below sprites. Text stays as it is |

For map lighting, weather or custom graphics driven by Lua, see [scene effects](../src/extract/api/README.md#scene-effects). These run before the display shader and supply its `scene` texture. The `background` and `info` textures retain the original game data.

## Write your own

Put a WGSL file in this folder, next to the executable's working directory. Its name without `.wgsl` is the name of the effect. While it is in use, the game loads it again within half a second of a change. If it has a mistake, the console names the line and the old version stays. A file named like a built-in effect replaces it.

```wgsl
@fragment
fn main(in: Input) -> @location(0) vec4f {
    let color = sharp(in.uv);
    // Turn everything but the text green.
    let text = info_at(vec2i(in.uv * SIZE)).x == 3u;
    return vec4f(select(color * vec3f(0.3, 1.0, 0.4), color, text), 1.0);
}
```

Each `@fragment` function is a pass. They run in the order of the file. The last one draws to the window, those before it to a floating-point image as large as the picture on the screen, which the next pass finds in `previous`. See `crt.wgsl` for a glow in two passes.

[effect.wgsl](../src/render/effect.wgsl) is put in front of each file. It declares:

| Name | Contents |
|---|---|
| `in.uv` | Position in the picture, 0 to 1 from the top left |
| `frame.output`, `frame.time`, `frame.number` | Size on the screen in pixels, seconds, and frame number |
| `scene` | The game's picture, `SIZE` pixels: 256 x 224, or 400 x 224 with a wide screen |
| `background` | The same without sprites |
| `info` | For each pixel: layer (`BACKDROP` 0, backgrounds 1 to 4, `SPRITE` 5), depth (0 is in front), palette index, brightness of the display (0 to 15) |
| `previous` | Result of the pass before. In the first pass, the scene |
| `smooth_sampler`, `pixel_sampler` | Linear and nearest sampling |
| `scene_at(p)`, `info_at(p)` | One pixel by its coordinates |
| `sharp(uv)`, `to_light(c)`, `to_screen(c)` | The default effect, and conversion to and from linear light |

Text and its windows are on background 3 during play.

To see an effect without a window, capture a frame. The picture is written to `target/frames` with 1024 x 896 pixels, or 1600 x 896 with `--wide`:

```powershell
.\Shadowjog.exe --headless --frames=1400 --input=700:Start,1000:Start --shader=crt --capture=1400
```
