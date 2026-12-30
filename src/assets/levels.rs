//! Editable visual maps. Each scene entrance refers to one shared map.
//! Build the files using the same painter as play, on an isolated game.
use crate::Game;
use crate::Host;
use crate::Result;
use crate::assets::Asset;
use crate::assets::Assets;
use crate::devices::Devices;
use crate::render::wide::{COLUMNS, ROWS};
use crate::state::tables::BACK;
use std::{fmt::Write as _, fs, io, path::Path};

const MAPS: u16 = 165;
const LAST_ENTRANCE: usize = 0x1f1;

fn index(rom: Assets) -> String {
    let mut list = String::from("scene,map,facing,x,y,z\n");
    for id in 0..=LAST_ENTRANCE {
        let p = Asset::Scenes + 9 * id;
        let offset = rom.u16(p);
        if offset == 0xffff {
            continue;
        }
        let descriptor =
            Asset::SceneData + ((offset as usize & 0x8000) << 1) + (offset as usize & 0x7fff);
        let map = rom.at(descriptor)[0];
        let facing = rom.at(p + 2)[0];
        let [x, y, z] = [3, 5, 7].map(|i| rom.u16(p + i));
        writeln!(list, "{id:03X},{map:02X},{facing},{x},{y},{z}").unwrap();
    }
    list
}

pub fn cells(g: &mut Game) -> Vec<u16> {
    (0..2 * COLUMNS * ROWS)
        .map(|i| BACK.word(g, 2 * i as u32))
        .collect()
}

pub const BORDER: usize = crate::devices::picture::MARGIN as usize / 8;
pub const PADDED: usize = COLUMNS + 2 * BORDER;
pub const LAYER: usize = PADDED * ROWS;

/// Steps chosen by hand for each map and side. The file explains them.
const MARGINS: &str = include_str!("margins.txt");
/// Hides actors that are not in front of it.
const PRIORITY: u16 = 0x2000;

fn used(tile: u16) -> bool {
    tile & 1023 != 0
}

fn extend_side(out: &mut [u16], right: bool, step: &str) {
    let mut v = [0i32; 9];
    for (v, word) in v.iter_mut().zip(step.split_whitespace()) {
        *v = word.parse().expect("number in margins.txt")
    }
    let [from, to, slope, period, start, end, down, begin, mode] = v;
    let index = |x: i32, y: i32| {
        let column = if right { COLUMNS as i32 - 1 - x } else { x };
        (column + BORDER as i32) as usize * ROWS + y as usize
    };
    let src = out.to_vec();
    let begin = if begin == 0 { -(BORDER as i32) } else { begin };
    for x in begin..end {
        for y in 0..ROWS as i32 {
            if !(from..to).contains(&(y - slope * (x >> 1))) {
                continue;
            }
            let source = match period {
                0 => None,
                1.. => {
                    let k = ((start - x + period - 1).div_euclid(period) * period).max(0);
                    Some((x + k, y + ((slope * k) >> 1) + down))
                }
                -3..0 => Some((-period - 1, start)),
                _ => Some((x.rem_euclid(4) - period, start + y % 2)),
            };
            let [mut front, mut back] = match source {
                Some((x, y)) if (0..ROWS as i32).contains(&y) => {
                    let i = index(x, y);
                    [src[i], src[i + LAYER]]
                }
                _ => [0; 2],
            };
            let at = index(x, y);
            let old = [out[at], out[at + LAYER]];
            if mode & 48 != 0 && used(front) {
                back = front
            }
            if mode & 32 != 0 {
                if old.iter().all(|&t| used(t)) {
                    continue;
                }
                front = if used(old[0]) { old[0] } else { old[1] }
            } else if mode & 16 != 0 {
                front = 0
            }
            let layers = match mode & 12 {
                4 => 0..1,
                8 => 1..2,
                _ => 0..2,
            };
            let new = [front, back];
            if mode & 1 != 0 && layers.clone().any(|l| used(old[l]))
                || mode & 2 != 0 && !layers.clone().any(|l| used(new[l]))
            {
                continue;
            }
            for l in layers {
                out[at + l * LAYER] = new[l]
            }
        }
    }
}

/// Add the margins to the two layers of a map, and repair its edges.
pub fn expand(id: u16, map: &[u16]) -> Vec<u16> {
    let mut out = vec![0; 2 * LAYER];
    for (layer, src) in map.chunks_exact(COLUMNS * ROWS).enumerate() {
        let start = layer * LAYER + BORDER * ROWS;
        out[start..start + src.len()].copy_from_slice(src);
    }
    let old = out.clone();
    for (side, right) in [("L", false), ("R", true)] {
        let name = format!("{id:02X}{side} ");
        if let Some(steps) = MARGINS.lines().find_map(|l| l.strip_prefix(&name)) {
            for step in steps.split(';') {
                extend_side(&mut out, right, step)
            }
        }
    }
    for i in 0..LAYER {
        let j = i + LAYER;
        if [out[i], out[j]] == [old[i], old[j]] {
            continue;
        }
        // Actors know the depth of the original tiles only. Inside the map, a
        // tile must not hide them where nothing did before.
        let inside = (BORDER..BORDER + COLUMNS).contains(&(i / ROWS));
        if inside && (old[i] | old[j]) & PRIORITY == 0 {
            out[i] &= !PRIORITY
        }
        // The back layer would cover a front layer without priority.
        let bare = inside && (old[i] | old[j]) & PRIORITY == 0;
        if bare || used(out[i]) && out[i] & PRIORITY == 0 {
            out[j] &= !PRIORITY
        }
    }
    out
}

/// The margins around the tiles of the original, without the repairs.
fn margins(id: u16, map: &[u16]) -> Vec<u16> {
    let mut out = expand(id, map);
    for (layer, src) in map.chunks_exact(COLUMNS * ROWS).enumerate() {
        let start = layer * LAYER + BORDER * ROWS;
        out[start..start + src.len()].copy_from_slice(src);
    }
    out
}

pub(crate) fn decode(text: &str) -> Result<Vec<u16>> {
    let mut rows = text.lines().filter(|l| !l.trim().is_empty());
    let mut map = vec![0; 2 * LAYER];
    for layer in 0..2 {
        for y in 0..ROWS {
            let line = rows.next().ok_or("missing tile row")?;
            let mut words = line.split_whitespace();
            for x in 0..PADDED {
                let word = words.next().ok_or("short tile row")?;
                map[layer * LAYER + x * ROWS + y] = u16::from_str_radix(word, 16)
                    .map_err(|_| format!("bad tile at layer {layer}, x {x}, y {y}"))?;
            }
            if words.next().is_some() {
                return Err("long tile row".into());
            }
        }
    }
    if rows.next().is_some() {
        return Err("extra tile rows".into());
    }
    Ok(map)
}

impl Game<'_> {
    /// Tile patches are independent from the entrance-specific world data.
    /// Without a valid file, the tiles stay and only the margins are added.
    pub(crate) fn level_tiles(&mut self, id: u16) -> Result<Option<Vec<u16>>> {
        self.active_map = None;
        let Some(dir) = &self.levels else {
            return self.at_once(|g| Ok(Some(margins(id, &cells(g)))));
        };
        let path = dir.join(format!("{id:02X}.map"));
        let read = || decode(&fs::read_to_string(&path).map_err(|e| e.to_string())?);
        let map = match read() {
            Ok(map) => map,
            Err(e) => {
                eprintln!("{}: {e}. Using the original tiles.", path.display());
                return self.at_once(|g| Ok(Some(margins(id, &cells(g)))));
            }
        };
        let (key, map) = if let Some(room) = &self.world.room
            && room.id >= crate::assets::world::FIRST
        {
            (room.id, if room.blank { vec![0; 2 * LAYER] } else { map })
        } else {
            (id, map)
        };
        let map = match crate::assets::patches::Document::open(&self.patches, key, &map) {
            Ok(doc) => {
                let tiles = doc.saved.clone();
                self.active_map = Some(doc);
                tiles
            }
            Err(e) => {
                eprintln!("Map {id:02X} patch: {e}. Using base map.");
                map
            }
        };
        self.install_map(&map)?;
        Ok(Some(map))
    }
    pub(crate) fn install_map(&mut self, map: &[u16]) -> Result {
        self.at_once(|g| {
            for layer in 0..2 {
                let start = layer * LAYER + BORDER * ROWS;
                for (i, &v) in map[start..start + COLUMNS * ROWS].iter().enumerate() {
                    let at = 2 * (layer * COLUMNS * ROWS + i) as u32;
                    if BACK.word(g, at) != v {
                        BACK.set_word(g, at, v)
                    }
                }
            }
            Ok(())
        })
    }
}

fn encode(map: &[u16]) -> String {
    let mut out = String::new();
    for layer in map.chunks_exact(LAYER) {
        for y in 0..ROWS {
            for x in 0..PADDED {
                if x != 0 {
                    out.push(' ')
                }
                write!(out, "{:04X}", layer[x * ROWS + y]).unwrap();
            }
            out.push('\n')
        }
        out.push('\n')
    }
    out
}

/// Publish a complete file without replacing an edit or another first launch.
fn publish(path: &Path, data: &[u8]) -> io::Result<bool> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, data)?;
    let result = fs::hard_link(&tmp, path);
    fs::remove_file(tmp)?;
    match result {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

pub fn unpack(rom: Assets, dir: &Path) -> Result<usize> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut count = 0;
    let mut painter = None;
    for id in 0..MAPS {
        let path = dir.join(format!("{id:02X}.map"));
        if path.exists() {
            continue;
        }
        if painter.is_none() {
            let devices = Devices::new(std::sync::Arc::clone(rom.0), None);
            painter = Some(Game::new(
                rom.0,
                devices,
                Host::new(true, true, usize::MAX)?,
            ));
        }
        let map = painter.as_mut().unwrap().at_once(|g| {
            g.load_map(id)?;
            Ok(cells(g))
        })?;
        count += publish(&path, encode(&expand(id, &map)).as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))? as usize;
    }
    let path = dir.join("scenes.csv");
    if !path.exists() {
        count += publish(&path, index(rom).as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))? as usize
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "needs ROM assets"]
    fn level_round_trip() {
        let rom = crate::test_assets();
        let dir = std::env::temp_dir().join(format!(
            "shadowjog-levels-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        assert_eq!(unpack(rom, &dir).unwrap(), 166);
        let list = fs::read_to_string(dir.join("scenes.csv")).unwrap();
        assert_eq!(list.lines().count(), 497);
        for prefix in ["003,64,", "1DC,2E,"] {
            assert!(list.lines().any(|l| l.starts_with(prefix)), "{prefix}")
        }
        let mut game = crate::test_game(99999);
        for id in (0..MAPS).rev() {
            let src = game
                .at_once(|g| {
                    g.load_map(id)?;
                    Ok(cells(g))
                })
                .unwrap();
            let map =
                decode(&fs::read_to_string(dir.join(format!("{id:02X}.map"))).unwrap()).unwrap();
            assert!(map == expand(id, &src), "map {id:02X}");
            // Repairs stay near the edges, and only where the file has steps.
            let steps = |side| {
                let name = format!("{id:02X}{side} ");
                MARGINS.lines().any(|l| l.starts_with(&name))
            };
            for x in 0..COLUMNS {
                if x < 34 && steps("L") || x >= COLUMNS - 34 && steps("R") {
                    continue;
                }
                for layer in 0..2 {
                    let at = layer * LAYER + (x + BORDER) * ROWS;
                    let from = (layer * COLUMNS + x) * ROWS;
                    assert!(
                        map[at..at + ROWS] == src[from..from + ROWS],
                        "map {id:02X} layer {layer} column {x}"
                    );
                }
            }
            // No scenery stops at the edge without a decision in the file.
            for (side, x) in [("L", 0), ("R", COLUMNS - 1)] {
                let bare = (0..ROWS)
                    .all(|y| !used(src[x * ROWS + y]) && !used(src[(COLUMNS + x) * ROWS + y]));
                assert!(bare || steps(side), "map {id:02X}{side} has no margin");
            }
        }
        let path = dir.join("00.map");
        let mut edited = decode(&fs::read_to_string(&path).unwrap()).unwrap();
        edited[0] = 42;
        edited[BORDER * ROWS] ^= 0x4000;
        fs::write(&path, encode(&edited)).unwrap();
        fs::remove_file(dir.join("01.map")).unwrap();
        assert_eq!(unpack(rom, &dir).unwrap(), 1);
        game.levels = Some(dir.clone());
        assert_eq!(game.level_tiles(0).unwrap().unwrap(), edited);
        assert_eq!(BACK.word(&mut game, 0), edited[BORDER * ROWS]);
        fs::write(&path, "bad row").unwrap();
        let tiles = cells(&mut game);
        assert_eq!(game.level_tiles(0).unwrap().unwrap(), margins(0, &tiles));
        assert_eq!(unpack(rom, &dir).unwrap(), 0);
        assert_eq!(fs::read_to_string(path).unwrap(), "bad row");
        fs::remove_dir_all(dir).unwrap();
    }
}
