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
/// A solid stair side with a sloping upper edge along its longer axis.
pub const RAIL: u16 = 3;
/// Upright cutouts. Fences follow their longer horizontal axis, at the smaller
/// bound of the other, and foliage faces the camera.
pub const FENCE: u16 = 4;
pub const PLANT: u16 = 5;
/// One solid piece of a bench, limited to bench artwork when baking.
pub const BENCH: u16 = 6;
/// A raised sidewalk. It is solid like a box, but only takes pavement artwork,
/// so that its rounded corners stay as drawn.
pub const KERB: u16 = 7;
pub const KINDS: [&str; 8] = [
    "box", "floor", "card", "rail", "fence", "plant", "bench", "kerb",
];
/// Height of the kerb faces in the artwork.
const KERB_HEIGHT: i32 = 5;
/// How much higher than the road some of their pictures are stored.
const STEP: i32 = 8;
/// From the far edge of a sidewalk picture to that of the top of its slabs.
const KERB_BACK: i32 = KERB_HEIGHT + 8;
/// Original shapes of the sidewalks: a straight part, the corners at the bottom,
/// at the sides and at the top of the screen, and two short ends.
const STRIP: u16 = 0x163;
const NEAR_CORNER: u16 = 0x164;
const END: u16 = 0x165;
const SIDE_CORNER: u16 = 0x167;
const FAR_CORNER: u16 = 0x16a;
const STUB: u16 = 0x16b;
pub const SIDEWALKS: [u16; 6] = [STRIP, NEAR_CORNER, END, SIDE_CORNER, FAR_CORNER, STUB];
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
            return Err(format!("Mesh {}: kind is 0 to 7, all art 0 or 1", i + 1));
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
        if entries[i].value == RAIL {
            i += 1;
            continue;
        }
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

// Stair sides are narrow solids alongside a flight of treads. Require a
// common base and a rise toward the high end to exclude walls and door posts.
fn stair_rail(bounds: [u16; 6], boxes: &[[u16; 6]]) -> bool {
    let b = bounds.map(|v| v as i16 as i32);
    let i = usize::from(b[4] - b[1] > b[3] - b[0]);
    let j = 1 - i;
    if b[j + 3] - b[j] >= 8 || b[i + 3] - b[i] < 15 {
        return false;
    }
    let mut steps = BTreeMap::new();
    for t in boxes {
        let t = t.map(|v| v as i16 as i32);
        if t[2] == b[2]
            && t[5] < b[5]
            && (b[i]..=b[i + 3]).contains(&t[i])
            && t[i + 3] <= b[i + 3] + 4
            && t[j + 3] - t[j] >= 10
            && ((t[j] - b[j + 3]).abs() <= 4 || (t[j + 3] - b[j]).abs() <= 4)
        {
            // A post can share the first tread's position.
            let z = steps.entry(t[i]).or_insert(t[5]);
            *z = (*z).min(t[5]);
        }
    }
    let mut last = b[2];
    let mut count = 0;
    for (_, z) in steps {
        if z > last {
            last = z;
            count += 1;
        }
    }
    count >= 6 && (4..=16).contains(&(b[5] - last))
}

/// Solids for the sidewalks. The kerb is a few units inside the edge of their
/// picture toward the viewer. The artwork is 32 units deep on the ground, and its
/// far edge is that of the raised top. Corners are two arms.
fn kerbs(parts: &[Boxless], level: i32) -> Vec<Entry> {
    const DEPTH: i32 = 39 - KERB_BACK;
    let mut out = vec![];
    for p in parts {
        let b = p.bounds.map(|v| v as i16 as i32);
        let Some(shape) = p.paved.filter(|_| b[2] <= level + STEP) else {
            continue;
        };
        // Some are stored at another level, but at the same place on the screen.
        let [x, y, right, far] = [b[0], b[1], b[3], b[4]].map(|v| v + b[2] - level);
        let wide = right - x > far - y;
        // Where the arms along y and along x begin, from the smaller bounds.
        let (along_y, along_x) = match shape {
            STRIP | STUB if wide => (None, Some(8)),
            STRIP | STUB => (Some(8), None),
            END if wide => (None, Some(4)),
            END => (Some(4), None),
            NEAR_CORNER => (Some(8), Some(8)),
            FAR_CORNER => (Some(32), Some(32)),
            _ if wide => (Some(4), Some(16)),
            _ => (Some(16), Some(4)),
        };
        // An arm toward larger bounds begins at the kerb of the other one.
        let start = |other: Option<i32>| other.filter(|&at| at <= 8).unwrap_or(0);
        // Otherwise it ends at the far edge of that one.
        let end = |other: Option<i32>, to: i32| match other {
            Some(at) if at > 8 => to - KERB_BACK,
            _ => to,
        };
        let arms = [
            along_y.map(|at| {
                [
                    x + at,
                    y + start(along_x),
                    x + at + DEPTH,
                    end(along_x, far),
                ]
            }),
            along_x.map(|at| {
                [
                    x + start(along_y),
                    y + at,
                    end(along_y, right),
                    y + at + DEPTH,
                ]
            }),
        ];
        for [x, y, right, far] in arms.into_iter().flatten() {
            out.push(Entry {
                value: KERB,
                extra: 0,
                bounds: [x, y, level, right, far, level + KERB_HEIGHT].map(|v| v as u16),
            })
        }
    }
    out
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
    let kerbs = kerbs(&boxless, level as i16 as i32);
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
        .filter(|s| !s.boxed)
        .filter(|s| match s.upright {
            true => !boxes.iter().any(|b| inside(s, b)),
            false => {
                let step = if s.paved.is_some() { STEP } else { 0 };
                s.bounds[2] as i16 as i32 > level as i16 as i32 + step
            }
        })
        .map(|s| s.entry(0, level as i16 as i32))
        .collect();
    let mut pieces = vec![floor];
    for &b in &boxes {
        let [x, y, z, right, far, top] = b.map(|n| n as i16 as i32);
        let piece = |kind, bounds: [i32; 6]| entry(kind, bounds.map(|n| n as u16));
        // Collision bounds include the last horizontal unit. These signatures
        // distinguish the original scenery even when its placement is mirrored.
        match [right - x, far - y, top - z] {
            // Park bench ($002E). Leave the middle below the seat open.
            [11, 27, 19] | [27, 11, 19] => {
                let mirror = right - x == 27;
                // The sprite spans 32 pixels: 24 along the seat and 8 across.
                // Two planks with daylight between them sit on the uprights.
                for [u, v, h, a, b, k] in [
                    [0, 0, 6, 7, 23, 8],
                    [6, 0, 10, 7, 23, 12],
                    [6, 0, 14, 7, 23, 16],
                    [0, 2, 0, 6, 3, 6],
                    [0, 20, 0, 6, 21, 6],
                    [6, 2, 8, 7, 3, 14],
                    [6, 20, 8, 7, 21, 14],
                ] {
                    let bounds = if mirror {
                        [x + v, y + u, z + h, x + b, y + a, z + k]
                    } else {
                        [x + u, y + v, z + h, x + a, y + b, z + k]
                    };
                    pieces.push(piece(BENCH, bounds));
                }
            }
            // The pot ($0177) is narrower than its 16 by 24 picture.
            [5, 5, 21] => pieces.push(piece(PLANT, [x - 2, y - 2, z, x + 5, y + 5, z + 24])),
            // Wooden bench ($0189). A thin seat on two legs, and one plank as its
            // back with daylight below it.
            [9, 35, 17] | [35, 9, 17] => {
                let mirror = right - x == 35;
                for [u, v, h, a, b, k] in [
                    [0, 1, 8, 5, 30, 9],
                    [7, 2, 10, 7, 30, 16],
                    [3, 9, 0, 4, 9, 8],
                    [3, 25, 0, 4, 25, 8],
                    [6, 3, 8, 6, 4, 12],
                    [6, 19, 8, 6, 20, 12],
                ] {
                    let bounds = if mirror {
                        [x + v, y + u, z + h, x + b, y + a, z + k]
                    } else {
                        [x + u, y + v, z + h, x + a, y + b, z + k]
                    };
                    pieces.push(piece(BENCH, bounds));
                }
            }
            // Iron railings ($00CD and $00E7). Their picture starts two units
            // before the box.
            [5, 32, 9] => pieces.push(piece(FENCE, [x + 1, y - 2, z, x + 1, y + 29, z + 14])),
            [32, 5, 9] => pieces.push(piece(FENCE, [x - 2, y + 1, z, x + 29, y + 1, z + 14])),
            // The balustrade of the morgue ($0217).
            [4, 15, 13] => pieces.push(piece(FENCE, [x, y - 2, z, x, y + 13, z + 16])),
            // Wire panels ($020A) and the panel above the door ($020D).
            [8, 31, 47] | [8, 15, 45] => {
                pieces.push(piece(FENCE, [x + 4, y, z, x + 4, y + 31, z + 48]));
            }
            _ => pieces.push(entry(if stair_rail(b, &boxes) { RAIL } else { BOX }, b)),
        }
    }
    pieces.extend(others);
    pieces.extend(kerbs);
    merge(pieces)
}

impl Boxless {
    /// The mesh of a picture, in a place with the main floor at `level`.
    fn entry(&self, extra: u16, level: i32) -> Entry {
        if self.tile {
            // One depth for all of it, but it lies on the floor. The middle
            // is at the same place on the screen.
            let b = self.bounds.map(|v| v as i16 as i32);
            let nearer = (b[2] + b[5]) / 2 - level;
            let side = (b[3] - b[0] + b[4] - b[1]) / 2 + 5;
            let [x, y] = [0, 1].map(|i| (b[i] + b[i + 3] - side) / 2 + nearer);
            return Entry {
                value: FLOOR,
                extra: 1,
                bounds: [x, y, level, x + side, y + side, level].map(|v| v as i16 as u16),
            };
        }
        let value = match (self.upright, self.card) {
            (_, true) => CARD,
            (true, _) => BOX,
            _ => FLOOR,
        };
        Entry {
            bounds: self.bounds,
            value,
            extra,
        }
    }
}

/// Walls and roofs that reach the side of the original map go on into the
/// margins, where the patches and the padding continue their picture.
fn extend(entries: &mut [Entry]) {
    /// Half the width of the original map, and how near its side an end must be.
    const SIDE: i32 = 384;
    const NEAR: i32 = 12;
    /// More than the margin.
    const MORE: i32 = 8 * BORDER as i32 + 24;
    for e in entries {
        let mut b = e.bounds.map(|v| v as i16 as i32);
        let (along_x, along_y) = (b[3] - b[0], b[4] - b[1]);
        if matches!(e.value, CARD | RAIL | PLANT | BENCH) || along_x.max(along_y) < 24 {
            continue;
        }
        let near = |d: i32| (SIDE - NEAR..SIDE + MORE).contains(&d);
        // To the left is larger x or smaller y, and to the right the opposite.
        if near(b[3] - b[1]) {
            if along_x >= along_y {
                b[3] += MORE
            } else {
                b[1] -= MORE
            }
        }
        if near(b[4] - b[0]) {
            if along_x >= along_y {
                b[0] -= MORE
            } else {
                b[4] += MORE
            }
        }
        e.bounds = b.map(|v| v as i16 as u16)
    }
}

/// Fill what the boxes leave open: first the margins, then pictures that are
/// larger than the boxes of their shapes, such as treetops and arches. What is
/// left was drawn later, by a patch, and mostly continues a wall.
pub fn complete(
    mut entries: Vec<Entry>,
    parts: &[Boxless],
    cells: &[u16],
    graphics: &Graphics,
) -> Vec<Entry> {
    /// Pixels that make it worth a mesh.
    const WORTH: usize = 12;
    extend(&mut entries);
    let art = art(cells, graphics);
    let unknown = |entries: &[Entry]| -> (Vec<Pixel>, BTreeSet<usize>) {
        let baked = bake(cells, graphics, entries);
        let open = (0..baked.len()).filter(|&i| baked[i].face == Face::Unknown);
        let open = open.collect();
        (baked, open)
    };
    let mut open = unknown(&entries).1;
    // The main floor comes first.
    let level = entries.first().map_or(64, |e| e.bounds[2] as i16 as i32);
    let mut spare: Vec<Entry> = (parts.iter())
        .map(|p| p.entry(!p.upright as u16, level))
        .collect();
    extend(&mut spare);
    let mut spare: Vec<_> = (spare.into_iter())
        .map(|e| {
            let pixels: Vec<_> = (open.iter().copied())
                .filter(|&i| takes(&e, art[i]) && hit(&e, i % WIDTH, i / WIDTH, 0.).is_some())
                .collect();
            (e, pixels)
        })
        .collect();
    // The largest first, so few are needed.
    loop {
        spare.retain(|(_, pixels)| pixels.len() >= WORTH);
        let Some(i) = (0..spare.len()).max_by_key(|&i| spare[i].1.len()) else {
            break;
        };
        let (entry, pixels) = spare.swap_remove(i);
        entries.push(entry);
        for i in pixels {
            open.remove(&i);
        }
        for (_, pixels) in &mut spare {
            pixels.retain(|i| open.contains(i))
        }
    }
    entries = merge(entries);
    for _ in 0..12 {
        let (baked, open) = unknown(&entries);
        let best = (entries.iter())
            .flat_map(|e| (0..6).map(move |side| (e, side)))
            .filter_map(|(e, side)| grow(e, side, &art, &baked, &open))
            .max_by_key(|&(gain, _)| gain);
        let Some((_, piece)) = best else { break };
        entries.push(piece);
        entries = merge(entries)
    }
    // Patches also continue the sidewalks, which are still on the main floor there.
    for _ in 0..12 {
        if !entries.iter().any(|e| e.value == KERB) {
            break;
        }
        let mut baked = bake(cells, graphics, &entries);
        let mut open = BTreeSet::new();
        for (i, p) in baked.iter_mut().enumerate() {
            if p.face == Face::Top && p.entry == 0 && art[i].is_some_and(|a| a.paved) {
                p.face = Face::Unknown;
                open.insert(i);
            }
        }
        let best = (entries.iter())
            .filter(|e| e.value == KERB)
            .flat_map(|e| (0..6).map(move |side| (e, side)))
            .filter_map(|(e, side)| grow(e, side, &art, &baked, &open))
            .max_by_key(|&(gain, _)| gain);
        let Some((_, piece)) = best else { break };
        entries.push(piece);
        entries = merge(entries)
    }
    entries
}
/// A piece that continues an entry at one of its sides, as far as pixels without
/// a mesh go on from there, and how many it adds. Sides are in the order of bounds.
fn grow(
    e: &Entry,
    side: usize,
    art: &[Option<Art>],
    baked: &[Pixel],
    open: &BTreeSet<usize>,
) -> Option<(usize, Entry)> {
    const FAR: i32 = 640;
    const WORTH: usize = 80;
    let b = e.bounds.map(|v| v as i16 as i32);
    let axis = side % 3;
    let length = [b[3] - b[0], b[4] - b[1]];
    // Walls go on along their length, or up and down.
    let along = axis == 2 && e.value == BOX || axis < 2 && length[axis] >= length[1 - axis];
    if matches!(e.value, CARD | RAIL | FENCE | PLANT | BENCH) || open.len() < WORTH || !along {
        return None;
    }
    let piece = |low: i32, high: i32| {
        let mut bounds = b;
        (bounds[axis], bounds[axis + 3]) = (low, high);
        Entry {
            bounds: bounds.map(|v| v as i16 as u16),
            ..e.clone()
        }
    };
    let full = match side {
        0..3 => piece(b[side] - if axis == 2 { 96 } else { FAR }, b[side] - 1),
        _ => piece(b[side] + 1, b[side] + if axis == 2 { 96 } else { FAR }),
    };
    let point = |e: &Entry, i: usize| {
        hit(e, i % WIDTH, i / WIDTH, 0.).filter(|h| axis != 2 || h.1 != Face::Top)
    };
    let mut ends: Vec<i32> = (open.iter())
        .filter(|&&i| takes(e, art[i]))
        .filter_map(|&i| Some(point(&full, i)?.2[axis] as i32))
        .collect();
    if ends.len() < WORTH {
        return None;
    }
    // Outward from the old end, without a gap. The end of a wall hides as much
    // of what follows as it is thick.
    let gap = 12
        + if axis < 2 {
            length[1 - axis].min(32)
        } else {
            0
        };
    let sign = if side < 3 { -1 } else { 1 };
    ends.sort_by_key(|v| v * sign);
    let mut end = b[side];
    for v in ends {
        if (v - end) * sign > gap {
            break;
        }
        end = v
    }
    let piece = match side {
        0..3 => piece(end, b[side] - 1),
        _ => piece(b[side] + 1, end),
    };
    if (end - b[side]) * sign <= 0 {
        return None;
    }
    let (mut gain, mut loss) = (0, 0);
    for i in 0..baked.len() {
        if !takes(e, art[i]) {
            continue;
        }
        if let Some((depth, ..)) = hit(&piece, i % WIDTH, i / WIDTH, 0.) {
            if baked[i].face == Face::Unknown {
                gain += 1
            } else if depth < baked[i].at[0] + baked[i].at[1] - 1. {
                loss += 1
            }
        }
    }
    // It should not come out in front of what already fits.
    (gain >= WORTH + 2 * loss).then(|| (gain - 2 * loss, piece))
}

/// What is needed to tell which graphic drew a pixel of the map.
#[derive(Default)]
pub struct Graphics {
    pub sources: Vec<TileSources>,
    /// Those of the ground, pavement and roofs. All others are upright scenery.
    pub flat: BTreeSet<u16>,
    /// Those of the sidewalks, without the gutter beside them.
    pub paved: BTreeSet<u16>,
    /// Original graphic number to the mesh kind that follows its silhouette.
    pub cutouts: BTreeMap<u16, u16>,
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
    Rail,
}
#[derive(Clone, Copy, Debug)]
pub struct Pixel {
    pub face: Face,
    pub entry: usize,
    /// Position in the world.
    pub at: [f32; 3],
}

// Leave an eight-unit post at the foot and a short level landing at the
// top. The same gradient clips the light ray in mod_effect.wgsl.
fn rail_gradient(b: [f32; 6]) -> (usize, f32) {
    let axis = usize::from(b[4] - b[1] > b[3] - b[0]);
    let run = (b[axis + 3] + 1. - b[axis] - 6.).max(1.);
    (axis, (b[5] - b[2] - 8.).max(0.) / run)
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
    if e.value == FENCE {
        let along_x = b[3] - b[0] > b[4] - b[1];
        let px = if along_x { b[1] - d } else { b[0] };
        let at = [px, px + d, up - px - d / 2.];
        let along = usize::from(!along_x);
        // Bars and wire are round, so light grazing the plane still reaches them.
        return (inside(at[along], along) && inside(at[2], 2)).then_some((
            px + at[1],
            Face::Card,
            at,
        ));
    }
    if matches!(e.value, CARD | PLANT) {
        let sum = (low[0] + high[0] + low[1] + high[1]) / 2.;
        let z = up - sum / 2.;
        let wide = (low[1] - high[0]..=high[1] - low[0]).contains(&d);
        return (wide && inside(z, 2)).then_some((
            sum,
            Face::Card,
            [(sum - d) / 2., (sum + d) / 2., z],
        ));
    }
    // The camera ray moves (+1, +1, -1). Intersect it with the
    // sloping plane before accepting either vertical side of the box.
    if e.value == RAIL {
        let (axis, slope) = rail_gradient(b);
        let edge = b[2] + 8. + slack + slope * (axis as f32 * d - b[axis]);
        let ramp = (up - d / 2. - edge) / (1. + slope);
        let top = up - d / 2. - high[2];
        let px = ramp.max(top).max(low[0]).max(low[1] - d);
        let at = [px, px + d, up - px - d / 2.];
        let face = if px == ramp {
            Face::Rail
        } else if px == top {
            Face::Top
        } else if px == low[0] {
            Face::Right
        } else {
            Face::Left
        };
        return (at[0] <= high[0] && at[1] <= high[1] && at[2] >= low[2]).then_some((
            px + at[1],
            face,
            at,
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

/// The graphic that owns the visible pixel, after map flips and layer priority.
#[derive(Clone, Copy)]
struct Art {
    flat: bool,
    paved: bool,
    cutout: Option<u16>,
}

fn art(cells: &[u16], graphics: &Graphics) -> Vec<Option<Art>> {
    let look = |i: usize| {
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
        })?;
        Some(Art {
            flat: graphics.flat.contains(&source),
            paved: graphics.paved.contains(&source),
            cutout: graphics.cutouts.get(&source).copied(),
        })
    };
    (0..WIDTH * HEIGHT).map(look).collect()
}
/// Whether an entry is for this kind of art.
fn takes(e: &Entry, art: Option<Art>) -> bool {
    // Use the original pixel owner, including through holes in combined tiles.
    art.is_some_and(|a| match e.value {
        FENCE | PLANT | BENCH => a.cutout == Some(e.value),
        KERB => a.paved,
        _ => e.extra != 0 || a.flat == (e.value == FLOOR),
    })
}

/// The original has sidewalks and what stands on them at the height of the road.
/// Put benches, lamps and railings on top of the kerbs, nearer to the viewer so
/// that they stay at the same place on the screen.
fn raised(entries: &[Entry]) -> Vec<Entry> {
    let bounds = |e: &Entry| e.bounds.map(|v| v as i16 as i32);
    let kerbs: Vec<_> = (entries.iter())
        .filter(|e| e.value == KERB)
        .map(bounds)
        .collect();
    let raise = |e: &Entry| {
        let b = bounds(e);
        let kerb = kerbs.iter().find(|k| {
            b[2] >= k[2]
                && (0..2).all(|i| b[i] >= k[i] - SLACK as i32 && b[i + 3] <= k[i + 3] + KERB_BACK)
        });
        let Some(up) = kerb.map(|k| k[5] - k[2]) else {
            return e.clone();
        };
        let [x, y, z, right, far, top] = b;
        Entry {
            bounds: [x - up, y - up, z + up, right - up, far - up, top + up].map(|v| v as u16),
            ..e.clone()
        }
    };
    (entries.iter())
        .map(|e| match e.value {
            FLOOR | KERB => e.clone(),
            _ => raise(e),
        })
        .collect()
}

/// Find the mesh of every pixel of the map, column by row as on the screen.
pub fn bake(cells: &[u16], graphics: &Graphics, entries: &[Entry]) -> Vec<Pixel> {
    let entries = &raised(entries)[..];
    let art = art(cells, graphics);
    let mut out: Vec<_> = art
        .iter()
        .map(|a| Pixel {
            face: a.map_or(Face::Empty, |_| Face::Unknown),
            entry: 0,
            at: [0.; 3],
        })
        .collect();
    let mut depths = vec![(true, f32::MAX); WIDTH * HEIGHT];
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
                    if !open[i] || !takes(e, art[i]) {
                        continue;
                    }
                    if let Some((depth, face, at)) = hit(e, x, y, slack) {
                        // An exact graphic match wins over overlapping generic boxes.
                        let depth = (!matches!(e.value, FENCE | PLANT | BENCH), depth);
                        if depth >= depths[i] {
                            continue;
                        }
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

/// The corners of a kerb where it meets another one. The artwork rounds these.
/// In the order of smaller and larger x, first at the smaller y.
fn round_corners(e: &Entry, entries: &[Entry]) -> u32 {
    let corners = |e: &Entry| {
        let [x, y, _, right, far, _] = e.bounds;
        [[x, y], [right, y], [x, far], [right, far]]
    };
    (0..4)
        .filter(|&i| {
            (entries.iter()).any(|o| o.value == KERB && o != e && corners(o)[i] == corners(e)[i])
        })
        .map(|i| 1 << i)
        .sum()
}

/// Entries that fit into the packed form, and words for each.
pub const MOST: usize = 384;
const WORDS: usize = 8;
/// Words of a header, the entries and all pixels.
pub const PACKED: usize = 4 + MOST * WORDS + WIDTH * HEIGHT;

/// mod_effect.wgsl reads height in sixteenths in bits 0..16, face in
/// 16..19 and the mesh index for slopes and cutouts in the remaining bits.
pub fn pack(pixels: &[Pixel], entries: &[Entry]) -> Vec<u32> {
    if entries.len() > MOST {
        eprintln!(
            "Only the first {MOST} of {} meshes cast shadows",
            entries.len()
        )
    }
    let entries = &raised(entries)[..];
    let count = entries.len().min(MOST);
    let mut out = vec![0; 4 + MOST * WORDS];
    out[0] = count as u32;
    for (e, words) in entries[..count]
        .iter()
        .zip(out[4..].chunks_exact_mut(WORDS))
    {
        let b = e.bounds.map(|v| v as i16 as f32);
        if e.value == RAIL {
            let (axis, slope) = rail_gradient(b);
            words[7] = slope.to_bits() | ((axis as u32) << 31);
        }
        if e.value == KERB {
            words[7] = round_corners(e, entries)
        }
        // The last unit on the ground counts.
        let b = [b[0], b[1], b[2], b[3] + 1., b[4] + 1., b[5]];
        for (word, v) in words.iter_mut().zip(b) {
            *word = v.to_bits()
        }
        words[6] = if e.value == BENCH { BOX } else { e.value } as u32;
    }
    out.extend(pixels.iter().map(|p| {
        let height = (p.at[2] * 16.).round() as i16 as u16;
        let owner = if p.entry < count && !matches!(p.face, Face::Empty | Face::Unknown) {
            p.entry as u32
        } else {
            0
        };
        owner << 19 | (p.face as u32) << 16 | height as u32
    }));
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
            Face::Rail => ([90, 215, 200], line(z, 8.)),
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
            ..Default::default()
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
    fn benches_have_open_legs_and_slatted_backs() {
        let saved = decode(9, crate::assets::patches::bundled_mesh(9).unwrap()).unwrap();
        for (bounds, mirror) in [
            ([368, 432, 64, 379, 459, 83], false),
            ([176, 416, 64, 203, 427, 83], true),
        ] {
            let entries = derive(vec![bounds], vec![]);
            let parts = &entries[1..];
            assert_eq!(parts.len(), 7);
            assert!(parts.iter().all(|e| e.value == BENCH && saved.contains(e)));
            let solid = |u: u16, v: u16, h: u16| {
                let (x, y) = if mirror { (v, u) } else { (u, v) };
                let point = [bounds[0] + x, bounds[1] + y, bounds[2] + h];
                parts
                    .iter()
                    .any(|e| (0..3).all(|i| (e.bounds[i]..=e.bounds[i + 3]).contains(&point[i])))
            };
            assert!(solid(3, 2, 3) && solid(3, 12, 7) && !solid(3, 12, 3));
            assert!(solid(6, 12, 11) && solid(6, 12, 15) && !solid(6, 12, 13));
        }
        // The wooden bench has two legs, and one plank above an open gap.
        for (bounds, mirror) in [
            ([578, 410, 64, 587, 445, 81], false),
            ([442, 242, 64, 477, 251, 81], true),
        ] {
            let parts = &derive(vec![bounds], vec![])[1..];
            assert_eq!(parts.len(), 6);
            let solid = |u: u16, v: u16, h: u16| {
                let (x, y) = if mirror { (v, u) } else { (u, v) };
                let point = [bounds[0] + x, bounds[1] + y, bounds[2] + h];
                (parts.iter())
                    .any(|e| (0..3).all(|i| (e.bounds[i]..=e.bounds[i + 3]).contains(&point[i])))
            };
            assert!(parts.iter().all(|e| e.value == BENCH));
            assert!(solid(3, 9, 3) && solid(3, 15, 8) && !solid(3, 15, 3));
            assert!(solid(7, 15, 13) && !solid(7, 15, 9));
        }
    }
    #[test]
    fn railings_follow_both_axes() {
        let saved = decode(9, crate::assets::patches::bundled_mesh(9).unwrap()).unwrap();
        for boxes in [
            vec![
                [501, 304, 64, 506, 336, 73],
                [501, 336, 64, 506, 368, 73],
                [501, 368, 64, 506, 400, 73],
                [501, 400, 64, 506, 432, 73],
                [501, 432, 64, 506, 464, 73],
            ],
            vec![
                [392, 477, 64, 424, 482, 73],
                [408, 477, 64, 440, 482, 73],
                [440, 477, 64, 472, 482, 73],
                [472, 477, 64, 504, 482, 73],
            ],
        ] {
            let fence = &derive(boxes, vec![])[1..];
            assert!(fence.iter().all(|e| e.value == FENCE));
            // Overlapping pieces lie on the saved railing.
            let whole = (saved.iter())
                .find(|s| {
                    s.value == FENCE
                        && fence.iter().all(|e| {
                            (0..3).all(|i| {
                                s.bounds[i] <= e.bounds[i] && s.bounds[i + 3] >= e.bounds[i + 3]
                            })
                        })
                })
                .unwrap();
            let b = whole.bounds.map(|v| v as f32);
            let [x, y] = [(b[0] + b[3]) / 2., (b[1] + b[4]) / 2.];
            let column = (y - x) as i32 + 384 + 8 * BORDER as i32;
            let row = 768 - ((x + y) / 2.) as i32 - 70;
            let (_, found, at) = hit(whole, column as usize, row as usize, 0.).unwrap();
            assert_eq!(found, Face::Card);
            assert!((at[0] - x).abs() < 2. && (at[1] - y).abs() < 2. && (at[2] - 70.).abs() < 2.);
        }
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
            card: false,
            tile: false,
            boxed: false,
            paved: None,
            bounds: [0, 0, 200, 50, 50, 200],
        };
        let pavement = Boxless {
            upright: false,
            card: false,
            tile: false,
            boxed: false,
            paved: None,
            bounds: [0, 0, 64, 50, 50, 64],
        };
        assert_eq!(
            derive(boxes, vec![roof, pavement]),
            [
                entry(FLOOR, 0, [65024, 65024, 64, 1535, 1535, 64]),
                entry(FENCE, 0, [98, 430, 64, 193, 430, 78]),
                entry(BOX, 0, [500, 429, 64, 507, 434, 119]),
                entry(FLOOR, 0, [0, 0, 200, 50, 50, 200]),
            ]
        );
    }
    #[test]
    fn sidewalks_are_raised() {
        const SLAB: u16 = 0x703;
        let part = |shape, bounds| Boxless {
            upright: false,
            card: false,
            tile: false,
            boxed: false,
            paved: Some(shape),
            bounds,
        };
        // The bottom corner of the square at the morgue with the strips beside it,
        // one of them stored 32 units lower and nearer to the viewer.
        let parts = vec![
            part(NEAR_CORNER, [348, 260, 64, 419, 331, 64]),
            part(STRIP, [420, 292, 32, 515, 339, 32]),
            part(STRIP, [348, 300, 64, 395, 395, 64]),
        ];
        let bench = [368, 304, 64, 379, 331, 83];
        let entries = derive(vec![bench], parts);
        let kerbs: Vec<_> = (entries.iter())
            .filter(|e| e.value == KERB)
            .map(|e| e.bounds)
            .collect();
        assert_eq!(
            kerbs,
            [[356, 268, 64, 382, 395, 69], [356, 268, 64, 483, 294, 69]]
        );
        // Only their common corner is round.
        for e in entries.iter().filter(|e| e.value == KERB) {
            assert_eq!(round_corners(e, &entries), 1);
        }
        // The bench stands on it, at the same place on the screen.
        for (e, up) in entries.iter().zip(raised(&entries)) {
            let by = if e.value == BENCH { 5 } else { 0 };
            let [x, y, z, ..] = e.bounds;
            assert_eq!(up.bounds[..3], [x - by, y - by, z + by]);
        }
        let mut sources = vec![TileSources::EMPTY; 1024];
        sources[1].pixels = [SLAB; 64];
        sources[2].pixels = [5; 64];
        let graphics = Graphics {
            sources,
            flat: [SLAB, 5].into(),
            paved: [SLAB].into(),
            ..Default::default()
        };
        let baked = bake(&vec![1; 2 * LAYER], &graphics, &entries);
        for (at, face) in [
            ([370, 285, 69], Face::Top),
            ([356, 350, 66], Face::Right),
            ([430, 268, 66], Face::Left),
            ([330, 330, 64], Face::Top),
        ] {
            let p = baked[screen(at)];
            assert_eq!(p.face, face, "{at:?}");
            assert!((p.at[2] - at[2] as f32).abs() <= 1.5, "{p:?}");
        }
        // Asphalt beside a rounded corner stays on the road.
        let baked = bake(&vec![2; 2 * LAYER], &graphics, &entries);
        assert_eq!(baked[screen([370, 285, 69])].at[2], 64.);
    }
    #[test]
    fn gaps_are_filled() {
        let mut sources = vec![TileSources::EMPTY; 1024];
        sources[1].pixels = [5; 64];
        let graphics = Graphics {
            sources,
            ..Default::default()
        };
        // The picture of a wall along x that goes on to both sides of its box,
        // higher up at one end, and of something round in front of it.
        let mut cells = vec![0; 2 * LAYER];
        let mut paint = |x: i32, y: i32, z: i32| {
            let i = screen([x, y, z]);
            cells[i % WIDTH / 8 * ROWS + i / WIDTH / 8] = 1
        };
        for x in 120..700 {
            for z in 72..150 {
                paint(x, 440, z)
            }
        }
        for d in -20..20 {
            for z in 80..110 {
                paint(260 - d, 260 + d, z)
            }
        }
        let floor = entry(FLOOR, 0, [65024, 65024, 64, 1535, 1535, 64]);
        let wall = entry(BOX, 0, [300, 440, 64, 500, 447, 160]);
        let tree = Boxless {
            upright: true,
            card: true,
            tile: false,
            boxed: true,
            paved: None,
            bounds: [236, 236, 72, 284, 284, 120],
        };
        let done = complete(
            vec![floor.clone(), wall],
            std::slice::from_ref(&tree),
            &cells,
            &graphics,
        );
        assert_eq!(done.len(), 3, "{done:?}");
        assert_eq!(done[0], floor);
        let [x, _, _, far, ..] = done[1].bounds;
        assert!(x <= 121 && far >= 699, "{done:?}");
        assert_eq!(done[2].value, CARD);
        let baked = bake(&cells, &graphics, &done);
        assert!(baked.iter().filter(|p| p.face == Face::Unknown).count() < 80);
        assert_eq!(baked[screen([260, 260, 95])].face, Face::Card);

        // A wall that ends at the side of the original map fills the margin.
        let mut walls = [
            entry(BOX, 0, [430, 40, 64, 435, 200, 100]),
            entry(BOX, 0, [430, 300, 64, 435, 400, 100]),
        ];
        extend(&mut walls);
        assert_eq!(walls[0].bounds[1] as i16, 40 - 96);
        assert_eq!(walls[1].bounds, [430, 300, 64, 435, 400, 100]);
        // A tile of the floor drawn like a card.
        let tile = Boxless {
            tile: true,
            bounds: [374, 334, 48, 401, 361, 80],
            ..tree
        };
        let mat = tile.entry(0, 64);
        assert_eq!(
            (mat.value, mat.bounds),
            (FLOOR, [371, 331, 64, 403, 363, 64])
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
