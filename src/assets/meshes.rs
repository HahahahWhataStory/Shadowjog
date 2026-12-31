//! The floors and walls behind a map's picture, for the debug overlay and later
//! for lighting. The original stores its scenery as shapes with solid boxes, which
//! give a first version. A .mesh file next to the tile patches replaces that.
use crate::Result;
use crate::assets::levels::{BORDER, LAYER, PADDED};
use crate::assets::world::Entry;
use crate::devices::picture::TileSources;
use crate::render::wide::ROWS;
use crate::scene::map::Boxless;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
};

/// Kinds of entry, in `value`. A box shows its top and the two sides toward the
/// viewer. A floor is only the top. A card stands upright and faces the viewer.
pub const BOX: u16 = 0;
pub const FLOOR: u16 = 1;
pub const CARD: u16 = 2;
pub const KINDS: [&str; 3] = ["box", "floor", "card"];
/// Size of the picture of a whole map, with its margins.
pub const WIDTH: usize = 8 * PADDED;
pub const HEIGHT: usize = 8 * ROWS;
/// How far art may stick out of its box, in pixels.
const SLACK: f32 = 4.;

pub struct Document {
    pub id: u16,
    /// From the original's boxes, not from a file.
    pub derived: bool,
    pub saved: Vec<Entry>,
    path: PathBuf,
    disk: Option<String>,
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
fn encode(id: u16, entries: &[Entry]) -> String {
    let mut out = format!("ShadowjogMesh 1 {id:02X}\n");
    for e in entries {
        write!(out, "{} {}", KINDS[e.value as usize], e.extra).unwrap();
        for v in e.bounds {
            write!(out, " {}", v as i16).unwrap()
        }
        out.push('\n')
    }
    out
}
fn decode(id: u16, text: &str) -> Result<Vec<Entry>> {
    let mut lines = text.lines();
    if lines.next() != Some(&format!("ShadowjogMesh 1 {id:02X}")) {
        return Err("wrong mesh version or map".into());
    }
    let entries = lines
        .enumerate()
        .map(|(i, line)| {
            let mut words = line.split_whitespace();
            let kind = words.next();
            let numbers: Option<Vec<i16>> = words.map(|w| w.parse().ok()).collect();
            match (KINDS.iter().position(|&k| Some(k) == kind), numbers) {
                (Some(kind), Some(n)) if n.len() == 7 => Ok(Entry {
                    value: kind as u16,
                    extra: n[0] as u16,
                    bounds: std::array::from_fn(|i| n[i + 1] as u16),
                }),
                _ => Err(format!("invalid mesh line {}", i + 2)),
            }
        })
        .collect::<Result<Vec<_>>>()?;
    validate(&entries)?;
    Ok(entries)
}
pub fn validate(entries: &[Entry]) -> Result {
    for (i, e) in entries.iter().enumerate() {
        let b = e.bounds.map(|v| v as i16);
        if e.value as usize >= KINDS.len() || e.extra > 1 {
            return Err(format!("Mesh {}: kind is 0 to 2, all art 0 or 1", i + 1));
        }
        if (0..3).any(|i| b[i] > b[i + 3]) {
            return Err(format!("Mesh {}: reversed bounds", i + 1));
        }
    }
    Ok(())
}

impl Document {
    pub fn open(dir: &Path, id: u16, derived: Vec<Entry>) -> Result<Self> {
        let path = dir.join(format!("{id:02X}.mesh"));
        let disk = read(&path)?;
        let text = disk
            .as_deref()
            .or_else(|| crate::assets::patches::bundled_mesh(id));
        let entries = text
            .map(|s| decode(id, s))
            .transpose()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            id,
            derived: entries.is_none(),
            saved: entries.unwrap_or(derived),
            path,
            disk,
        })
    }
    pub fn save(&mut self, entries: &[Entry]) -> Result {
        validate(entries)?;
        if read(&self.path)? != self.disk {
            return Err("Mesh file changed on disk. Reopen before editing.".into());
        }
        let text = encode(self.id, entries);
        let tmp = self
            .path
            .with_extension(format!("mesh.{}.tmp", std::process::id()));
        fs::create_dir_all(self.path.parent().unwrap())
            .and_then(|_| fs::write(&tmp, &text))
            .and_then(|_| fs::rename(&tmp, &self.path))
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.disk = Some(text);
        self.saved = entries.to_vec();
        self.derived = false;
        Ok(())
    }
}

/// Join entries that continue each other, such as the pieces of a fence.
fn merge(mut entries: Vec<Entry>) -> Vec<Entry> {
    let mut i = 0;
    while i < entries.len() {
        let e = entries[i].bounds.map(|v| v as i16 as i32);
        let next = (i + 1..entries.len()).find_map(|j| {
            if (entries[j].value, entries[j].extra) != (entries[i].value, entries[i].extra) {
                return None;
            }
            let f = entries[j].bounds.map(|v| v as i16 as i32);
            let same = |axis: usize| e[axis] == f[axis] && e[axis + 3] == f[axis + 3];
            let touch = |axis: usize| e[axis] <= f[axis + 3] + 1 && f[axis] <= e[axis + 3] + 1;
            (0..3)
                .find(|&n| touch(n) && (0..3).all(|m| m == n || same(m)))
                .map(|axis| (j, axis, e[axis].min(f[axis]), e[axis + 3].max(f[axis + 3])))
        });
        let Some((j, axis, low, high)) = next else {
            i += 1;
            continue;
        };
        entries.remove(j);
        entries[i].bounds[axis] = low as u16;
        entries[i].bounds[axis + 3] = high as u16;
        // The longer entry may now touch an earlier one.
        i = 0
    }
    entries
}

/// The boxes of the scenery and the walls, roofs and pavement without boxes, on
/// a floor at the height where most of it stands.
pub fn derive(boxes: Vec<[u16; 6]>, boxless: Vec<Boxless>) -> Vec<Entry> {
    let mut levels = BTreeMap::new();
    for b in &boxes {
        *levels.entry(b[2]).or_insert(0) += 1;
    }
    let level = levels
        .into_iter()
        .max_by_key(|&(_, n)| n)
        .map_or(64, |(z, _)| z);
    let entry = |value, bounds| Entry {
        bounds,
        value,
        extra: 0,
    };
    // Wide enough for the margins.
    let [near, far] = [-512i16 as u16, 1535];
    let floor = entry(FLOOR, [near, near, level, far, far, level]);
    // Leave out what the main floor hides, and what already has a box.
    let inside = |s: &Boxless, b: &[u16; 6]| {
        (0..3).all(|i| {
            let [low, high, from, to] =
                [s.bounds[i], s.bounds[i + 3], b[i], b[i + 3]].map(|v| v as i16 as i32);
            low >= from - SLACK as i32 && high <= to + SLACK as i32
        })
    };
    let others: Vec<_> = boxless
        .into_iter()
        .filter(|s| match s.upright {
            true => !boxes.iter().any(|b| inside(s, b)),
            false => s.bounds[2] as i16 > level as i16,
        })
        .map(|s| entry(if s.upright { BOX } else { FLOOR }, s.bounds))
        .collect();
    let boxes = boxes.into_iter().map(|b| entry(BOX, b));
    merge([floor].into_iter().chain(boxes).chain(others).collect())
}

/// What is needed to tell which graphic drew a pixel of the map.
#[derive(Default)]
pub struct Graphics {
    pub sources: Vec<TileSources>,
    /// Those of the ground, pavement and roofs. All others are upright scenery.
    pub flat: BTreeSet<u16>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Face {
    /// There is no picture here.
    Empty,
    /// There is a picture, but no mesh.
    Unknown,
    /// Up.
    Top,
    /// Toward smaller x, the lower right of the screen.
    Right,
    /// Toward smaller y, the lower left of the screen.
    Left,
    /// Toward the viewer.
    Card,
}
#[derive(Clone, Copy, Debug)]
pub struct Pixel {
    pub face: Face,
    pub entry: usize,
    /// Position in the world.
    pub at: [f32; 3],
}

/// The nearest point of an entry behind the center of a pixel, and a distance.
fn hit(e: &Entry, x: usize, y: usize, slack: f32) -> Option<(f32, Face, [f32; 3])> {
    // Along a line of sight, y - x stays the same.
    let d = x as f32 + 0.5 - (384 + 8 * BORDER) as f32;
    let up = 768. - (y as f32 + 0.5);
    let b = e.bounds.map(|v| v as i16 as f32);
    let low = [b[0], b[1], b[2]].map(|v| v - slack);
    let high = [b[3] + 1., b[4] + 1., b[5]].map(|v| v + slack);
    let inside = |v: f32, i: usize| (low[i]..=high[i]).contains(&v);
    if e.value == CARD {
        let sum = (low[0] + high[0] + low[1] + high[1]) / 2.;
        let z = up - sum / 2.;
        let wide = (low[1] - high[0]..=high[1] - low[0]).contains(&d);
        return (wide && inside(z, 2)).then_some((
            sum,
            Face::Card,
            [(sum - d) / 2., (sum + d) / 2., z],
        ));
    }
    let on = |face, px: f32| {
        let at = [px, px + d, up - px - d / 2.];
        (0..3)
            .all(|i| match (face, i) {
                (Face::Top, 2) | (Face::Right, 0) | (Face::Left, 1) => true,
                _ => inside(at[i], i),
            })
            .then_some((at[0] + at[1], face, at))
    };
    let top = on(Face::Top, up - high[2] - d / 2.);
    if e.value == FLOOR {
        return top;
    }
    // At most one of the three is visible, except on a shared edge.
    top.or_else(|| on(Face::Right, low[0]))
        .or_else(|| on(Face::Left, low[1] - d))
}

/// Find the mesh of every pixel of the map, column by row as on the screen.
pub fn bake(cells: &[u16], graphics: &Graphics, entries: &[Entry]) -> Vec<Pixel> {
    let mut out = vec![
        Pixel {
            face: Face::Empty,
            entry: 0,
            at: [0.; 3]
        };
        WIDTH * HEIGHT
    ];
    let mut flat = vec![false; WIDTH * HEIGHT];
    for (i, pixel) in out.iter_mut().enumerate() {
        let (x, y) = (i % WIDTH, i / WIDTH);
        let cell = x / 8 * ROWS + y / 8;
        let mut pair = [cells[cell], cells[cell + LAYER]];
        if pair[1] & 0x2000 > pair[0] & 0x2000 {
            pair.swap(0, 1)
        }
        let source = pair.into_iter().find_map(|word| {
            let u = if word & 0x4000 != 0 { 7 - x % 8 } else { x % 8 };
            let v = if word & 0x8000 != 0 { 7 - y % 8 } else { y % 8 };
            let source = graphics.sources.get((word & 1023) as usize)?;
            Some(source.pixels[8 * v + u] & 0x3fff).filter(|&s| s != 0)
        });
        if let Some(source) = source {
            pixel.face = Face::Unknown;
            flat[i] = graphics.flat.contains(&source)
        }
    }
    let mut depths = vec![f32::MAX; WIDTH * HEIGHT];
    // Pixels just outside of every mesh go to the nearest one after that.
    for slack in [0., SLACK] {
        let open: Vec<_> = out.iter().map(|p| p.face == Face::Unknown).collect();
        for (index, e) in entries.iter().enumerate() {
            if slack != 0. && e.value == FLOOR {
                continue;
            }
            let b = e.bounds.map(|v| v as i16 as i32);
            let s = slack as i32 + 2;
            let columns = [b[1] - b[3], b[4] - b[0]].map(|v| v + 384 + 8 * BORDER as i32);
            let rows = [
                768 - (b[3] + b[4]) / 2 - b[5],
                768 - (b[0] + b[1]) / 2 - b[2],
            ];
            let range = |[a, b]: [i32; 2], n: usize| {
                (a - s).clamp(0, n as i32) as usize..(b + s).clamp(0, n as i32) as usize
            };
            for y in range(rows, HEIGHT) {
                for x in range(columns, WIDTH) {
                    let i = y * WIDTH + x;
                    if !open[i] || e.extra == 0 && flat[i] != (e.value == FLOOR) {
                        continue;
                    }
                    if let Some((depth, face, at)) = hit(e, x, y, slack)
                        && depth < depths[i]
                    {
                        depths[i] = depth;
                        out[i] = Pixel {
                            face,
                            entry: index,
                            at,
                        }
                    }
                }
            }
        }
    }
    out
}

/// Colors for the overlay as RGBA. Lines are 32 units apart on the ground and 16
/// upward, and dark where one mesh ends. Checkered pink has no mesh yet.
pub fn paint(pixels: &[Pixel]) -> Vec<u8> {
    let line = |v: f32, step: f32| v.rem_euclid(step) < 1.;
    let color = |(i, p): (usize, &Pixel)| {
        let [x, y, z] = p.at;
        let (rgb, grid) = match p.face {
            Face::Empty => return [0; 4],
            Face::Unknown => {
                let odd = (i % WIDTH / 4 + i / WIDTH / 4) % 2;
                return [[255, 0, 200, 230], [90, 0, 70, 230]][odd];
            }
            Face::Top => ([70, 200, 90], line(x, 32.) || line(y, 32.)),
            Face::Right => ([60, 130, 255], line(y, 32.) || line(z, 16.)),
            Face::Left => ([255, 130, 40], line(x, 32.) || line(z, 16.)),
            Face::Card => ([250, 225, 60], line(y - x, 16.) || line(z, 16.)),
        };
        let ends = [i.checked_sub(1), i.checked_sub(WIDTH)]
            .into_iter()
            .flatten()
            .any(|j| {
                let q = &pixels[j];
                !matches!(q.face, Face::Empty | Face::Unknown)
                    && (q.entry, q.face) != (p.entry, p.face)
            });
        let [r, g, b] = rgb;
        match (ends, grid) {
            (true, _) => [r / 5, g / 5, b / 5, 230],
            (_, true) => [r, g, b, 230],
            _ => [r, g, b, 120],
        }
    };
    pixels.iter().enumerate().flat_map(color).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(value: u16, extra: u16, bounds: [u16; 6]) -> Entry {
        Entry {
            bounds,
            value,
            extra,
        }
    }
    /// The pixel that shows a point of the world.
    fn screen([x, y, z]: [i32; 3]) -> usize {
        let column = 384 + 8 * BORDER as i32 + y - x;
        (768 - (x + y) / 2 - z) as usize * WIDTH + column as usize
    }
    #[test]
    fn faces_and_positions() {
        let mut sources = vec![TileSources::EMPTY; 1024];
        sources[1].pixels = [5; 64];
        sources[2].pixels = [6; 64];
        // Mirrored cells must be read from the other side.
        sources[3].pixels = std::array::from_fn(|i| if i % 8 < 4 { 5 } else { 6 });
        let graphics = Graphics {
            sources,
            flat: [5].into(),
        };
        let floor = entry(FLOOR, 0, [0, 0, 64, 1023, 1023, 64]);
        let solid = entry(BOX, 0, [400, 400, 64, 439, 439, 104]);
        let card = entry(CARD, 0, [400, 400, 64, 439, 439, 104]);
        let mut cells = vec![2; 2 * LAYER];
        let points = [
            (Face::Top, [420, 420, 104]),
            (Face::Right, [400, 420, 84]),
            (Face::Left, [420, 400, 84]),
        ];
        let baked = bake(&cells, &graphics, &[floor.clone(), solid.clone()]);
        for (face, at) in points {
            let p = baked[screen(at)];
            assert_eq!((p.face, p.entry), (face, 1));
            assert!(
                (0..3).all(|i| (p.at[i] - at[i] as f32).abs() <= 1.5),
                "{p:?}"
            );
        }
        assert_eq!(baked[screen([200, 200, 64])].face, Face::Unknown);
        let p = bake(&cells, &graphics, &[card])[screen([420, 420, 84])];
        assert_eq!(p.face, Face::Card);
        // Ground art shows through a box, unless it takes all art.
        cells.fill(1);
        let baked = bake(&cells, &graphics, &[floor.clone(), solid.clone()]);
        assert!(
            points
                .iter()
                .all(|p| baked[screen(p.1)].face == Face::Top && baked[screen(p.1)].entry == 0)
        );
        let all = Entry { extra: 1, ..solid };
        let baked = bake(&cells, &graphics, &[floor.clone(), all]);
        assert!(points.iter().all(|p| baked[screen(p.1)].entry == 1));
        for (word, ground_side) in [(3, 0), (0x4003, 7)] {
            cells.fill(word);
            let baked = bake(&cells, &graphics, std::slice::from_ref(&floor));
            assert_eq!(baked[ground_side].face, Face::Top);
            assert_eq!(baked[7 - ground_side].face, Face::Unknown);
        }
        cells.fill(0);
        let baked = bake(&cells, &graphics, &[floor]);
        assert!(baked.iter().all(|p| p.face == Face::Empty));
    }
    #[test]
    fn derived_pieces_are_joined() {
        // Fence, fence, a post at its side and a roof.
        let fence = |x| [x, 429, 64, x + 32, 434, 73];
        let boxes = vec![
            fence(100),
            [500, 429, 64, 507, 434, 119],
            fence(164),
            fence(132),
        ];
        let roof = Boxless {
            upright: false,
            bounds: [0, 0, 200, 50, 50, 200],
        };
        let pavement = Boxless {
            upright: false,
            bounds: [0, 0, 64, 50, 50, 64],
        };
        assert_eq!(
            derive(boxes, vec![roof, pavement]),
            [
                entry(FLOOR, 0, [65024, 65024, 64, 1535, 1535, 64]),
                entry(BOX, 0, [100, 429, 64, 196, 434, 73]),
                entry(BOX, 0, [500, 429, 64, 507, 434, 119]),
                entry(FLOOR, 0, [0, 0, 200, 50, 50, 200]),
            ]
        );
    }
    #[test]
    fn files_round_trip() {
        let entries = vec![
            entry(BOX, 0, [-8i16 as u16, 2, 3, 4, 5, 6]),
            entry(FLOOR, 1, [1, 2, 3, 4, 5, 3]),
        ];
        let text = encode(9, &entries);
        assert_eq!(decode(9, &text).unwrap(), entries);
        assert!(decode(8, &text).is_err());
        assert!(decode(9, &format!("{text}wall 0 1 2 3 4 5 6\n")).is_err());
        assert!(decode(9, &format!("{text}box 0 9 2 3 4 5 6\n")).is_err());
        let dir = std::env::temp_dir().join(format!("shadowjog-meshes-{}", std::process::id()));
        let mut doc = Document::open(&dir, 0x200, vec![]).unwrap();
        assert!(doc.derived);
        doc.save(&entries).unwrap();
        let mut again = Document::open(&dir, 0x200, vec![]).unwrap();
        assert_eq!((again.derived, &again.saved), (false, &entries));
        again.save(&entries[1..]).unwrap();
        assert!(doc.save(&entries).unwrap_err().contains("changed on disk"));
        fs::remove_dir_all(dir).unwrap();
        for id in 0..165 {
            if let Some(text) = crate::assets::patches::bundled_mesh(id) {
                decode(id, text).unwrap();
            }
        }
    }
}
