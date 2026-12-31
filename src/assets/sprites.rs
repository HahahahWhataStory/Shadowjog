//! Pictures of actors for the shaders of mods. A kind of actor has a sheet, and
//! everyone in a scene has a mask of the pixels now drawn, to cast a shadow.
use super::{Asset, Assets, Place};
use crate::Result;

/// Each picture has a square of its own, one for each direction.
const CELL: usize = 128;
const DIRECTIONS: usize = 8;
/// Where the actor stands in it.
const FOOT: [usize; 2] = [64, 96];

/// The same for a mask. It has the lowest row that is drawn, counted from where
/// the actor stands, and then a bit for each pixel.
pub(crate) const MASK: usize = 96;
pub(crate) const MASK_FOOT: [usize; 2] = [48, 72];
pub(crate) const MASK_WORDS: usize = 1 + MASK * MASK / 32;
/// As many as there are actors.
pub(crate) const MASKS: usize = 44;

/// The first frame of the first pose in all directions, as RGBA.
pub(crate) fn sheet(rom: Assets, kind: u16) -> Result<((u32, u32), Vec<u8>)> {
    let pixels = draw(rom, kind).ok_or(format!("Actor kind {kind} has no picture"))?;
    Ok((((CELL * DIRECTIONS) as u32, CELL as u32), pixels))
}
/// Give every pixel that is not clear, from the corner of the picture, with its
/// color. `layout` is what `Field::AnimationFrame` holds. The tiles are before it.
fn picture(rom: Assets, layout: u16, mut put: impl FnMut(i32, i32, usize)) -> Option<[i32; 2]> {
    let place = Place::frame(layout);
    let layout = rom.find(place)?;
    let (columns, rows) = ((layout.get(2)? & 15) as usize, (layout[2] >> 4) as usize);
    let looks = layout.get(3..3 + columns * rows)?;
    let parts: Vec<_> = (0..looks.len()).filter(|&i| looks[i] & 32 == 0).collect();
    let tiles = place + -4 * parts.len() as i32;
    for (part, &i) in parts.iter().enumerate() {
        for quarter in 0..4 {
            let (right, lower) = (quarter & 1, quarter >> 1);
            // The upper and lower half are apart, each with two graphics.
            let packed = rom.find(tiles + 4 * part + 2 * lower)?.get(..2)?;
            let packed = super::word(packed, 0);
            let half = Place::linked(0x8e + (packed & 63) as u8, packed & 0xffc0);
            let bits = rom.find(half + 32 * right)?.get(..32)?;
            for at in 0..64 {
                let (x, y) = (at % 8, at / 8);
                let color = [0, 1, 16, 17].iter().rev().fold(0, |n, &p| {
                    n << 1 | (bits[2 * y + p] >> (7 - x) & 1) as usize
                });
                if color == 0 {
                    continue;
                }
                let flip = |v: usize, bit| if looks[i] & bit != 0 { 15 - v } else { v };
                put(
                    (16 * (i / rows) + flip(8 * right + x, 64)) as i32,
                    (16 * (i % rows) + flip(8 * lower + y, 128)) as i32,
                    color,
                )
            }
        }
    }
    Some([layout[0] as i32, layout[1] as i32])
}
/// The mask of a picture, with the actor at `at` in quarters of a pixel.
/// It is empty if there is no picture.
pub(crate) fn mask(rom: Assets, layout: u16, at: [i32; 2]) -> [u32; MASK_WORDS] {
    let mut mask = [0; MASK_WORDS];
    let mut pixels = vec![];
    let Some(corner) = picture(rom, layout, |x, y, _| pixels.push([x, y])) else {
        return mask;
    };
    // The same rounding as in project_sprite.
    let start = [0, 1].map(|i| MASK_FOOT[i] as i32 + ((at[i] - 2 * corner[i]) >> 2) - (at[i] >> 2));
    let mut lowest = 0;
    for pixel in pixels {
        let [x, y] = [0, 1].map(|i| start[i] + pixel[i]);
        let inside = 0..MASK as i32;
        if inside.contains(&x) && inside.contains(&y) {
            let bit = y as usize * MASK + x as usize;
            mask[1 + bit / 32] |= 1 << (bit % 32);
            lowest = lowest.max(y)
        }
    }
    mask[0] = (lowest - MASK_FOOT[1] as i32) as u32;
    mask
}
fn draw(rom: Assets, kind: u16) -> Option<Vec<u8>> {
    let byte = |p: Place, i: usize| rom.find(p)?.get(i).copied();
    let word = |p: Place| Some(u16::from_le_bytes([byte(p, 0)?, byte(p, 1)?]));
    let kinds = (rom.link(Asset::Kinds) - rom.link(Asset::Poses)) / 2;
    if u32::from(kind) >= kinds {
        return None;
    }
    // The same steps as in set_pose and animate. Poses are in the upper half.
    let upper = |v: &u16| *v >= 0x8000;
    let table = word(Asset::Poses + 2 * kind as usize).filter(upper)?;
    let header = Asset::PoseData + word(Asset::PoseData + table).filter(upper)?;
    let sequence = header + 8;
    let palette = byte(header, 2)? as u32;
    let colors = rom.find(Asset::ActorPalettes + (palette << 5))?.get(..30)?;
    let mut pixels = vec![0; 4 * CELL * CELL * DIRECTIONS];
    for direction in 0..DIRECTIONS {
        let cursor = byte(sequence + direction, 0)?;
        let frame = word(sequence + cursor as u32)?;
        let base = Place::frame(frame);
        let size = byte(base, 0)? as usize;
        let after = rom.link(base + 1 + 4 * size) as u16;
        let layout = after ^ if frame < 0x8000 { 0x8000 } else { 0 };
        let mut drawn = vec![];
        let corner = picture(rom, layout, |x, y, color| drawn.push((x, y, color)))?;
        let [left, top] = [0, 1].map(|i| FOOT[i] as i32 - corner[i] / 2);
        for (x, y, color) in drawn {
            let (x, y) = (left + x, top + y);
            let inside = 0..CELL as i32;
            if !inside.contains(&x) || !inside.contains(&y) {
                continue;
            }
            let rgb = super::word(colors, 2 * color - 2);
            let to = 4 * ((y as usize * DIRECTIONS + direction) * CELL + x as usize);
            for c in 0..3 {
                let v = (rgb >> (5 * c) & 31) as u8;
                pixels[to + c] = v << 3 | v >> 2
            }
            pixels[to + 3] = 255
        }
    }
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Field;

    #[test]
    #[ignore = "needs ROM assets"]
    fn cars_have_four_directions() {
        let rom = crate::test_assets();
        let (size, car) = sheet(rom, 130).unwrap();
        assert_eq!(size, (1024, 128));
        let cell = |pixels: &[u8], d: usize| -> Vec<[u8; 4]> {
            (0..CELL * CELL)
                .map(|i| 4 * ((i / CELL * DIRECTIONS + d) * CELL + i % CELL))
                .map(|at| pixels[at..at + 4].try_into().unwrap())
                .collect()
        };
        for d in [0, 2, 4, 6] {
            let picture = cell(&car, d);
            assert_eq!(picture, cell(&car, d + 1));
            // Both ends are about as far from where it stands.
            let drawn = |x: usize| (0..CELL).any(|y| picture[y * CELL + x][3] != 0);
            let left = (0..CELL).find(|&x| drawn(x)).unwrap();
            let right = (0..CELL).rfind(|&x| drawn(x)).unwrap();
            assert!((60..=64).contains(&(right - left + 1)), "{left} {right}");
            assert!((left + right).abs_diff(127) <= 4, "{left} {right}");
        }
        assert_ne!(cell(&car, 0), cell(&car, 4));
        // The same car with other paint.
        let silver = sheet(rom, 126).unwrap().1;
        assert_ne!(car, silver);
        let shape = |p: &[u8]| p.chunks(4).map(|p| p[3]).collect::<Vec<_>>();
        assert_eq!(shape(&car), shape(&silver));
        // Every other number gives a picture or an error.
        assert!((0..=u16::MAX).filter(|&k| sheet(rom, k).is_ok()).count() > 100);
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn masks_have_the_shape_of_actors() {
        let mut game = crate::test_game(4568);
        game.scripts = Some(game.load_scripts().unwrap());
        assert_eq!(game.run(), Err(String::new()));
        let rom = game.rom;
        let drawn = |mask: &[u32]| -> Vec<[usize; 2]> {
            (0..MASK * MASK)
                .filter(|bit| mask[1 + bit / 32] >> (bit % 32) & 1 != 0)
                .map(|bit| [bit % MASK, bit / MASK])
                .collect()
        };
        let mut seen = 0;
        for i in (0..=game.get(Field::LastActor(0)) as u32).step_by(2) {
            let actor = game.get(Field::Active(i)) as u32;
            let frame = game.get(Field::AnimationFrame(actor));
            if frame == 0 || game.get(Field::Flags(actor)) & 128 != 0 {
                continue;
            }
            let all = mask(rom, frame, [0, 0]);
            let still = drawn(&all);
            let lowest = still.iter().map(|p| p[1]).max().unwrap();
            assert_eq!(all[0] as i32, lowest as i32 - MASK_FOOT[1] as i32);
            assert!(still.len() > 20, "frame {frame:04X}: {}", still.len());
            // Whole pixels do not move it, as it is relative to where it stands.
            assert_eq!(still, drawn(&mask(rom, frame, [400, -84])));
            seen += 1
        }
        assert!(seen > 1, "{seen} actors");
        // Any number gives a mask, even if there is no such picture.
        for frame in (0..=u16::MAX).step_by(7) {
            mask(rom, frame, [0, 0]);
        }
    }
}
