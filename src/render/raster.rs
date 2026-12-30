//! Draws the picture without a graphics card, for captures and machines without a wgpu adapter.
//! Same indexed tiles, sprite order and integer lighting as scene.wgsl.
use crate::devices::picture::{HEIGHT, Picture, Row, SHEET_BYTES, WIDTH};

#[derive(Clone, Copy, Default)]
struct Pixel {
    color: usize,
    priority: usize,
    shader: u32,
}

fn sprites(p: &Picture) -> Vec<Pixel> {
    let mut layer = vec![Pixel::default(); WIDTH * HEIGHT];
    for s in p.sprites.iter().rev() {
        let n = s.size as i32;
        let look = s.look as usize;
        let start = (look >> 16 & 7) * 512 + (look >> 8 & 1) * (look >> 19 & 3) * 256;
        for y in s.y.max(0)..(s.y + n).min(HEIGHT as i32) {
            let v = if look & 0x8000 == 0 {
                y - s.y
            } else {
                n - 1 - y + s.y
            } as usize;
            for x in s.x.max(0)..(s.x + n).min(WIDTH as i32) {
                let u = if look & 0x4000 == 0 {
                    x - s.x
                } else {
                    n - 1 - x + s.x
                } as usize;
                let id = (look & 256) | ((look + v / 8 * 16) & 240) | ((look + u / 8) & 15);
                let index = p.atlas[((start + id) & 2047) * 64 + (v & 7) * 8 + (u & 7)] as usize;
                if index != 0 {
                    layer[y as usize * WIDTH + x as usize] = Pixel {
                        color: 128 + (look >> 9 & 7) * 16 + index,
                        priority: look >> 12 & 3,
                        shader: s.shader,
                    }
                }
            }
        }
    }
    layer
}

fn background(p: &Picture, r: &Row, i: usize, x: usize) -> Pixel {
    let [left, top] = r.scroll[i];
    let (u, v) = (left as usize + x, top as usize);
    let large = (r.mode >> (4 + i) & 1) as usize;
    let (cx, cy) = (u >> (3 + large), v >> (3 + large));
    let map = r.maps[i] as usize;
    let page = (map >> 2) + (cx >> 5 & map & 1) + (cy >> 5 & (map >> 1) & 1) * (1 + (map & 1));
    let at = (page * 2048 + 2 * ((cx & 31) + 32 * (cy & 31))) & 65535;
    let entry = u16::from_le_bytes([p.memory[at], p.memory[at + 1]]) as usize;
    let mask = 7 + large * 8;
    let flipped = |x: usize, f| if entry & f == 0 { x & mask } else { !x & mask };
    let (u, v) = (flipped(u, 16384), flipped(v, 32768));
    let tile = (entry + u / 8 + 16 * (v / 8)) & 1023;
    let mode0 = r.mode & 7 == 0;
    let (base, colors, count) = if mode0 || i >= 2 {
        (2 * SHEET_BYTES, 4, 4096)
    } else {
        (0, 16, 2048)
    };
    let tile = (r.tiles[i] as usize * (count / 8) + tile) % count;
    let index = p.atlas[base + tile * 64 + (v & 7) * 8 + (u & 7)] as usize;
    let color = if index == 0 {
        0
    } else {
        index + (entry >> 10 & 7) * colors + if mode0 { 32 * i } else { 0 }
    };
    Pixel {
        color,
        priority: entry >> 13 & 1,
        shader: 0,
    }
}

fn masked(r: &Row, i: usize, x: u8) -> bool {
    let select = r.windows[i / 2] >> (4 * (i % 2));
    let [a, b, c, d] = r.edges;
    let first = (a..=b).contains(&x) ^ (select & 1 != 0);
    let second = (c..=d).contains(&x) ^ (select & 4 != 0);
    match select & 10 {
        0 => false,
        2 => first,
        8 => second,
        _ => match r.window_logic[i / 4] >> (2 * (i % 4)) & 3 {
            0 => first || second,
            1 => first && second,
            2 => first != second,
            _ => first == second,
        },
    }
}

fn compose(p: &Picture, r: &Row, x: usize, sprite: Pixel) -> u32 {
    let level = r.brightness & 15;
    if r.brightness & 128 != 0 || level == 0 {
        return 0;
    }
    let mut screens = [r.main_layers, r.sub_layers];
    let mut front = [(15, 5, Pixel::default()); 2];
    let mode = r.mode & 15;
    for i in 0..5 {
        let bit = 1 << i;
        if (screens[0] | screens[1]) & bit == 0 || i == 3 && mode & 7 != 0 {
            continue;
        }
        if masked(r, i, x as u8) {
            screens[0] &= !(r.masked_main & bit);
            screens[1] &= !(r.masked_sub & bit)
        }
        let pix = if i == 4 {
            sprite
        } else {
            background(p, r, i, x)
        };
        if pix.color == 0 {
            continue;
        }
        let depth = match i {
            4 => 10 - 3 * pix.priority,
            2 if mode == 9 => [11, 0][pix.priority],
            2 if mode == 1 => [12, 8][pix.priority],
            _ => [5, 6, 11, 12][i] - 3 * pix.priority,
        };
        let kind = if i == 4 && pix.color < 192 { 6 } else { i };
        for j in 0..2 {
            if screens[j] & bit != 0 && depth < front[j].0 {
                front[j] = (depth, kind, pix)
            }
        }
    }
    let [(_, kind, main), (_, other, sub)] = front;
    let (control, math) = (r.blend_source, r.blend_mode);
    let flag = if masked(r, 5, x as u8) { 2 } else { 1 };
    let black = control >> 6 & flag != 0;
    let blend = control >> 4 & flag == 0 && (math & 63) >> kind & 1 != 0;
    let empty = other == 5;
    let screen = control & 2 != 0;
    let rgb = |v: u32| [v & 31, v >> 5 & 31, v >> 10 & 31];
    let shade = |pix: Pixel| {
        let c = rgb(p.colors[pix.color] as u32);
        match pix.shader {
            1 => [31; 3],
            2 => [(3 * c[0] + 6 * c[1] + c[2]) / 10; 3],
            _ => c,
        }
    };
    let a = if black { [0; 3] } else { shade(main) };
    let b = if screen && !empty {
        shade(sub)
    } else {
        rgb(r.blend_color)
    };
    let mut result = 0;
    for i in 0..3 {
        let mut v = a[i];
        if blend {
            v = if math & 128 == 0 {
                v + b[i]
            } else {
                v.saturating_sub(b[i])
            };
            if math & 64 != 0 && !black && !(screen && empty) {
                v /= 2
            }
        }
        v = v.min(31) * (level as u32 + 1) / 16;
        result = result << 8 | v << 3 | v >> 2
    }
    result
}

/// Preserve the original 2x capture size and minifb overlay coordinates.
pub fn pixels(p: &Picture) -> Vec<u32> {
    let mut out = vec![0; WIDTH * HEIGHT * 4];
    let layer = sprites(p);
    for (y, r) in p.rows.iter().enumerate() {
        let start = y * 4 * WIDTH;
        for x in 0..WIDTH {
            let c = compose(p, r, x, layer[y * WIDTH + x]);
            out[start + 2 * x..start + 2 * x + 2].fill(c)
        }
        out.copy_within(start..start + 2 * WIDTH, start + 2 * WIDTH)
    }
    out
}

/// Count visibly lit frames in headless mode. Stop on the first colored pixel.
pub fn visible(p: &Picture) -> bool {
    if !p.lit() {
        return false;
    }
    let layer = sprites(p);
    for (y, r) in p.rows.iter().enumerate() {
        for x in 0..WIDTH {
            if compose(p, r, x, layer[y * WIDTH + x]) != 0 {
                return true;
            }
        }
    }
    false
}
