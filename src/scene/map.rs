//! Building a scene's map from its shapes. A screen cell can show up to three
//! layers of tiles. Each combination becomes one tile, found through a hash
//! table with use counts, and is drawn into video memory at the end.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place, meshes};
use crate::devices::picture::TileSources;
use crate::state::Field;
use crate::state::tables::*;
use std::collections::BTreeSet;

const NONE: u16 = 0xffff;
/// Steps to the next block, along a row and to the one below.
const ROW: u16 = 0x7e;
const COLUMN: u16 = 0x82;
const LAYERS: [Buffer; 3] = [TILE_FAR, TILE_MIDDLE, TILE_NEAR];
/// The stack of free tile numbers.
const FREE_TOP: Field = Field::Local5(0);
/// The next free group of depths.
const GROUP_TOP: Field = Field::Local6(0);

/// Position of one part of a shape while it is painted.
struct Part {
    /// Cell of the row's start, and depth.
    at: u16,
    depth: u16,
    mirror: u16,
    palette: u16,
    priority: u16,
}

/// Bounds of one picture of the scenery, near corner first.
#[derive(Clone)]
pub(crate) struct Boxless {
    pub upright: bool,
    /// All of it is as far from the viewer, such as the top of a tree.
    pub card: bool,
    /// A card with the outline of a floor tile. Its corners are empty.
    pub tile: bool,
    /// Its shape has boxes, which may still be smaller than the picture.
    pub boxed: bool,
    /// The number of its shape, if it is a sidewalk.
    pub paved: Option<u16>,
    pub bounds: [u16; 6],
}

impl Game<'_> {
    /// Load the ground, palettes and both layers of a map.
    pub(crate) fn load_map(&mut self, id: u16) -> Result {
        self.map_id = id;
        self.set(Field::Temp4(0), id);
        self.devices.elapse(8);
        let entry = Asset::Maps + id.wrapping_mul(3) as u32;
        let block = self.follow(entry);
        self.unpack(block, MAP_SOURCE, None)?;
        // The original reads part of the link again.
        self.data16(entry + 2);
        self.devices.elapse(16);
        let kind = MAP_SOURCE.word(self, 0);
        self.set(Field::Backdrop(0), kind);
        let set = 2 * MAP_SOURCE.get(self, 2) as u32;
        let blocks = Asset::SceneryData + self.data16(Asset::GroundTiles + set) as u32;
        let colors = Asset::SceneryData + self.data16(Asset::GroundColors + set) as u32;
        let mut p = 3;
        self.lay_ground(&mut p)?;
        self.clear_tiles(true)?;
        self.reset_palettes();
        self.clear_map()?;
        self.place_blocks(blocks, colors)?;
        self.clear_depths()?;
        self.set(Field::Shapes(0), p as u16);
        let count = MAP_SOURCE.get(self, p);
        p += 1;
        if count != 0 {
            self.paint_shapes(&mut p, count, FRONT, 0)?;
            self.clear_depths()?
        }
        let count = MAP_SOURCE.get(self, p);
        p += 1;
        if count != 0 {
            self.clear_tiles(false)?;
            self.paint_shapes(&mut p, count, BACK, 0x2000)?
        }
        self.split_layers()
    }

    /// Numbers for a line of blocks, one more than the count given.
    fn ground_line(&mut self, x: &mut u16, count: u16, value: u16, step: u16) {
        if count >= 0x8000 {
            return;
        }
        for _ in 0..=count {
            if *x < 0xfff {
                GROUND.set_word(self, *x as u32, value)
            }
            *x = x.wrapping_add(step);
            self.devices.elapse(870)
        }
    }
    fn lay_ground(&mut self, p: &mut u32) -> Result {
        for i in (0..0x1000).step_by(2) {
            GROUND.set_word(self, i, 0);
            self.devices.elapse(80)
        }
        let count = MAP_SOURCE.get(self, *p);
        *p += 1;
        for _ in 0..count {
            let op = MAP_SOURCE.word(self, *p);
            let mut x = op & 0x3ffe;
            let turned = op & 0x4000 != 0;
            if op < 0x8000 {
                let [value, length] = [2, 3].map(|i| MAP_SOURCE.get(self, *p + i) as u16);
                *p += 4;
                let step = if turned { COLUMN } else { ROW };
                self.ground_line(&mut x, length, value, step)
            } else {
                let [value, width, height] = [2, 3, 4].map(|i| MAP_SOURCE.get(self, *p + i) as u16);
                *p += 5;
                if turned {
                    self.ground_border(x, value, width, height)
                }
                for row in 0..=height {
                    let mut start = x;
                    self.ground_line(&mut start, width, value, ROW);
                    if row == height {
                        break;
                    }
                    let mut start = x.wrapping_add(0x80);
                    self.ground_line(&mut start, width.wrapping_sub(1), value, ROW);
                    x = x.wrapping_add(0x82)
                }
            }
            self.drawing_time(500)?
        }
        Ok(())
    }
    /// The graphics in the ground of the map just loaded, for the editor. Lays
    /// the ground again, over whatever has taken its place in memory.
    pub(crate) fn ground_graphics(&mut self) -> Result<BTreeSet<u16>> {
        let set = 2 * MAP_SOURCE.get(self, 2) as u32;
        let blocks = Asset::SceneryData + self.data16(Asset::GroundTiles + set) as u32;
        self.lay_ground(&mut 3)?;
        let used: BTreeSet<_> = (0..0xbc0)
            .step_by(2)
            .filter(|x| x & 0x40 == 0)
            .map(|x| GROUND.word(self, 0x400 + x))
            .filter(|&block| block != 0)
            .collect();
        Ok(used
            .into_iter()
            .flat_map(|block| (0..8).map(move |i| (block, i)))
            .map(|(block, i)| self.data16(blocks + block.wrapping_shl(4) as u32 + 2 * i) & 0x3fff)
            .filter(|&tile| tile != 0)
            .collect())
    }
    /// The pictures of all scenery on the map just loaded, for the editor. A
    /// picture with a depth for each column stands upright, such as an upper
    /// wall. One with a depth for each tile lies flat, such as pavement or a
    /// roof. Also gives the graphics of all that is flat and has no boxes, without
    /// the ground.
    pub(crate) fn boxless_shapes(
        &mut self,
        graphics: &mut meshes::Graphics,
    ) -> Result<Vec<Boxless>> {
        let mut found = vec![];
        let mut p = self.get(Field::Shapes(0)) as u32;
        for _ in 0..2 {
            let count = MAP_SOURCE.get(self, p);
            p += 1;
            for _ in 0..count {
                let shape = MAP_SOURCE.word(self, p);
                let near = |i| MAP_SOURCE.at(p + i);
                let high = |bit: u16| if shape & bit != 0 { -256 } else { 0 };
                let z = near(2).get(self, 0) as i8 as i32 * 8;
                let x = (near(3).get(self, 0) as i32 + high(0x2000)) * 4;
                let y = (near(4).get(self, 0) as i32 + high(0x4000)) * 4;
                p += 5;
                let data = Asset::ShapeData
                    + self.data16(Asset::Shapes + ((shape << 1) & 0x3fff) as u32) as u32;
                let boxed = self.data8(data + 7) != 0;
                // Rows and columns as in paint_shapes, in tiles of the map.
                let mirror = shape & 0x8000 != 0;
                let offset = self.data16(data + if mirror { 3 } else { 1 });
                let depth = (x + y) >> 1;
                let row = ((768 - depth - z) >> 3) + (offset as i8 as i32 >> 1);
                let column = ((y - x + 384) >> 3) + ((offset as i16 as i32 + 128) >> 8);
                let depth = depth + self.data16(data + 5) as i16 as i32;
                for i in 0..self.data8(data) as u32 {
                    let q = data + 8 + 5 * i;
                    let picture = self.data16(q);
                    let [down, right, shift] = [2, 3, 4].map(|i| self.data8(q + i) as i32);
                    let side = if mirror { -1 } else { 1 };
                    let at = [column + side * right, row + down / 2];
                    let turn = if (picture & 0x8000 != 0) ^ mirror {
                        -1
                    } else {
                        1
                    };
                    let mut own = BTreeSet::new();
                    let part = self.boxless_part(picture, at, turn, depth + shift, z, &mut own);
                    // Grass and paving at the foot of railings and curbs is drawn
                    // upright, but it is ground.
                    if matches!(shape & 0x1fff, 0x0c3 | 0x16d | 0x16e) {
                        graphics.flat.append(&mut own);
                        continue;
                    }
                    let number = shape & 0x1fff;
                    let paved = Some(number).filter(|n| meshes::SIDEWALKS.contains(n));
                    if paved.is_some() {
                        graphics.paved.extend(&own)
                    }
                    if !boxed && part.as_ref().is_some_and(|p| !p.upright) {
                        graphics.flat.append(&mut own)
                    }
                    // A composite tile may show the foreground and several
                    // things behind it. Keep the individual graphic numbers.
                    let kind = match shape & 0x1fff {
                        0x02e | 0x189 => Some(meshes::BENCH),
                        0x177 => Some(meshes::PLANT),
                        0x0cd | 0x0e7 | 0x20a | 0x20d | 0x217 => Some(meshes::FENCE),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        graphics
                            .cutouts
                            .extend(own.into_iter().map(|tile| (tile, kind)));
                    }
                    found.extend(part.map(|p| Boxless { boxed, paved, ..p }))
                }
            }
        }
        Ok(found)
    }
    /// The bounds of one picture. `turn` is the direction of its columns.
    fn boxless_part(
        &mut self,
        picture: u16,
        [column, row]: [i32; 2],
        turn: i32,
        depth: i32,
        level: i32,
        tiles: &mut BTreeSet<u16>,
    ) -> Option<Boxless> {
        let data = self.follow(Asset::Pictures + (picture.wrapping_mul(3) & 0x7fff) as u32);
        let size = self.data8(data) as i32;
        let upright = self.data8(data + 1) & 0x80 != 0;
        let mut p = data + 2;
        let mut points: Vec<[i32; 3]> = vec![];
        let [columns, rows] = [size & 15, size >> 4];
        let mut corners = 0;
        for i in 0..=columns {
            let mut own = depth;
            for j in 0..=rows {
                if !upright || j == 0 {
                    own = depth + self.data8(p) as i32;
                    p += 1
                }
                let tile = self.data16(p);
                p += 2;
                if tile == 0 {
                    corners += i32::from((i == 0 || i == columns) && (j == 0 || j == rows));
                    continue;
                }
                tiles.insert(tile & 0x3fff);
                // On a line of sight, y - x is constant. An upright column has the
                // depth of its middle.
                let edges: &[i32] = if upright { &[4] } else { &[0, 8] };
                for edge in edges {
                    let across = 8 * (column + turn * i) + edge - 384;
                    for up in [768 - 8 * (row + j), 760 - 8 * (row + j)] {
                        let (sum, z) = if upright {
                            (2 * own, up - own)
                        } else {
                            (2 * (up - level), level)
                        };
                        points.push([(sum - across) / 2, (sum + across) / 2, z])
                    }
                }
            }
        }
        let bound = |i: usize| {
            let values = || points.iter().map(move |p| p[i]);
            Some([values().min()?, values().max()?])
        };
        let [mut x, mut y, z] = [bound(0)?, bound(1)?, bound(2)?];
        let sums = || points.iter().map(|p| p[0] + p[1]);
        // The columns of a wall are 8 apart.
        let card = upright && columns > 0 && sums().max()? - sums().min()? <= 4 * columns;
        if upright && !card {
            // A wall runs along one axis. Add the outer halves of its end columns.
            if x[1] - x[0] > y[1] - y[0] {
                x = [x[0] - 4, x[1] + 4]
            } else if y[1] - y[0] > x[1] - x[0] {
                y = [y[0] - 4, y[1] + 4]
            }
        }
        // The last unit counts, as in the boxes.
        let last = |[low, high]: [i32; 2]| (high - 1).max(low);
        Some(Boxless {
            upright,
            card,
            tile: card && corners == 4 && rows > 0 && 2 * columns >= 3 * rows,
            boxed: false,
            paved: None,
            bounds: [x[0], y[0], z[0], last(x), last(y), z[1]].map(|v| v as u16),
        })
    }
    /// Edges and corners around a field have the numbers that
    /// follow that of its middle.
    fn ground_border(&mut self, start: u16, value: u16, width: u16, height: u16) {
        let corner = |g: &mut Self, x: u16, v: u16| {
            if x < 0xfff {
                GROUND.set_word(g, x as u32, v)
            }
        };
        let [w, h] = [width.wrapping_sub(1), height.wrapping_sub(1)];
        if start >= 0x80 {
            GROUND.set_word(self, start as u32 - 0x80, value + 7)
        }
        let mut x = start.wrapping_sub(2);
        self.ground_line(&mut x, w, value + 1, ROW);
        corner(self, x, value + 5);
        x = x.wrapping_add(0x82);
        self.ground_line(&mut x, h, value + 2, COLUMN);
        x = start.wrapping_add(2);
        self.ground_line(&mut x, h, value + 3, COLUMN);
        corner(self, x, value + 6);
        x = x.wrapping_add(0x7e);
        self.ground_line(&mut x, w, value + 4, ROW);
        corner(self, x, value + 8)
    }

    /// Forget all combinations. The second layer starts
    /// over with every tile number free.
    fn clear_tiles(&mut self, first: bool) -> Result {
        self.set(FREE_TOP, 0x7fe);
        for i in (2..0x800u32).step_by(2) {
            if first {
                TILE_FREE.set_word(self, i - 2, i as u16);
                TILE_USES.set_word(self, i, NONE)
            } else {
                // From the bottom up, as the first layer took them from the top.
                TILE_FREE.set_word(self, i - 2, 0x800 - i as u16)
            }
        }
        TILE_USES.set_word(self, 0, NONE);
        TILE_FREE.set_word(self, 0x7fe, 0);
        for i in (0..0x200).step_by(2) {
            TILE_HEADS.set_word(self, i, NONE)
        }
        self.drawing_time(50_000)?;
        self.combine([0; 3]);
        Ok(())
    }
    /// The number of the tile that combines these layers. A mirrored
    /// form of a known one is found as well.
    fn combine(&mut self, key: [u16; 3]) -> u16 {
        let (sum, carry) = key[0].overflowing_add(key[1]);
        let sum = sum.wrapping_add(key[2]).wrapping_add(carry as u16);
        let head = 2 * (sum & 255) as u32;
        let mut t = TILE_HEADS.word(self, head);
        while t < 0x8000 {
            self.devices.elapse(330);
            let layers = LAYERS.map(|p| p.word(self, t as u32));
            let turned = layers[0] ^ key[0];
            // Below an empty layer there is nothing to compare.
            let same = turned & 0x3fff == 0
                && (layers[1] | key[1] == 0
                    || layers[1] ^ key[1] == turned
                        && (layers[2] | key[2] == 0 || layers[2] ^ key[2] == turned));
            if same {
                let uses = TILE_USES.word(self, t as u32);
                TILE_USES.set_word(self, t as u32, uses.wrapping_add(1));
                return t >> 1 | turned;
            }
            t = TILE_NEXT.word(self, t as u32)
        }
        self.devices.elapse(520);
        let top = self.get(FREE_TOP);
        let t = TILE_FREE.word(self, top as u32);
        self.set(FREE_TOP, top.wrapping_sub(2));
        let i = t as u32;
        TILE_USES.set_word(self, i, 0);
        TILE_LAST.set_word(self, i, 0x8000 | (2 * (sum & 255)));
        for (p, v) in LAYERS.into_iter().zip(key) {
            p.set_word(self, i, v)
        }
        let old = TILE_HEADS.word(self, head);
        TILE_NEXT.set_word(self, i, old);
        TILE_HEADS.set_word(self, head, t);
        TILE_LAST.set_word(self, old as u32, t);
        t >> 1
    }
    /// One use less. Without any the number becomes free again.
    fn drop_tile(&mut self, cell: u16) {
        let t = (cell & 0x3ff) as u32 * 2;
        let uses = TILE_USES.word(self, t).wrapping_sub(1);
        TILE_USES.set_word(self, t, uses);
        if uses < 0x8000 {
            return;
        }
        let top = self.get(FREE_TOP).wrapping_add(2);
        TILE_FREE.set_word(self, top as u32, t as u16);
        self.set(FREE_TOP, top);
        let next = TILE_NEXT.word(self, t);
        let last = TILE_LAST.word(self, t);
        if last >= 0x8000 {
            TILE_HEADS.set_word(self, (last & 0x7fff) as u32, next)
        } else {
            TILE_NEXT.set_word(self, last as u32, next)
        }
        if next < 0x8000 {
            TILE_LAST.set_word(self, next as u32, last)
        }
        self.devices.elapse(300)
    }

    fn reset_palettes(&mut self) {
        self.forget_palettes();
        // A mistake of the original: this was meant for a transfer, but lands
        // in the outline of an actor.
        self.set(Field::BoundBottom(28), 0x2200)
    }
    pub(crate) fn forget_palettes(&mut self) {
        self.set(Field::ColorCount(0), 0);
        for i in (0..0x94).step_by(2) {
            PALETTES.set_word(self, i, NONE)
        }
        self.set(Field::ColorsPending(0), 0);
        for p in [Field::CycleUpload(0), Field::CycleCount(0)] {
            self.set(p, 0)
        }
        for p in [
            Field::CycleRate as fn(u32) -> Field,
            Field::CycleTime,
            Field::CycleStep,
        ] {
            for i in [0, 2] {
                self.set(p(i), 0)
            }
        }
        self.devices.elapse(9000)
    }
    /// Slot of a palette, taken when it is first used. Some palettes
    /// bring a range of cycling colors.
    fn palette_slot(&mut self, palette: u16) -> u16 {
        let p = 2 * palette as u32;
        let slot = PALETTES.word(self, p);
        if slot < 0x8000 {
            return slot;
        }
        let slot = self.get(Field::ColorCount(0)).wrapping_add(1);
        PALETTES.set_word(self, p, slot);
        self.set(Field::ColorCount(0), slot);
        self.set(Field::MapPalette(2 * slot as u32), palette);
        let cycle = (0..0x12)
            .step_by(3)
            .map(|i| Asset::FixedPalettes + i)
            .find(|&r| self.data8(r) == palette as u8);
        let x = self.get(Field::CycleCount(0)) as u32;
        if let Some(r) = cycle
            && x != 4
        {
            let data = self.data16(r + 1);
            let q = Asset::ColorData + data as u32;
            let first = self.data16(q) | slot << 4;
            self.set(Field::CycleColor(x), first);
            for (to, from) in [
                (Field::CycleSize as fn(u32) -> Field, 2),
                (Field::CycleRate, 4),
                (Field::CycleLength, 6),
            ] {
                let v = self.data16(q + from);
                self.set(to(x), v)
            }
            self.set(Field::CycleSource(x), data.wrapping_add(8));
            self.set(Field::CycleCount(0), x as u16 + 2)
        }
        slot
    }
    /// A ground block covers two by four cells of the front layer.
    fn place_blocks(&mut self, blocks: Place, colors: Place) -> Result {
        let mut x = 0xbbeu32;
        loop {
            let block = GROUND.word(self, 0x400 + x);
            if block != 0 {
                let color = self.data8(colors + block as u32);
                let palette = self.palette_slot(color as u16) << 10;
                let at = (x & 0xff80) << 2 | (x & 0x3f) << 1;
                let data = blocks + block.wrapping_shl(4) as u32;
                for (i, cell) in [0, 0x80, 0x100, 0x180, 2, 0x82, 0x102, 0x182]
                    .into_iter()
                    .enumerate()
                {
                    let tile = self.data16(data + 2 * i as u32);
                    if tile != 0 {
                        let v = self.combine([tile, 0, 0]) | palette;
                        FRONT.set_word(self, at + cell, v);
                        self.devices.elapse(420)
                    }
                }
                self.drawing_time(560)?
            }
            if x < 2 {
                return self.drawing_time(120);
            }
            x = (x - 2) & 0xffbf;
            self.drawing_time(110)?
        }
    }
    pub(crate) fn clear_depths(&mut self) -> Result {
        self.set(GROUP_TOP, 0);
        for i in (0..0xc00).step_by(2) {
            GROUPS.set_word(self, i, NONE)
        }
        self.drawing_time(62_000)
    }

    fn paint_shapes(&mut self, p: &mut u32, count: u8, layer: Buffer, priority: u16) -> Result {
        self.set(Field::Temp2(0), priority);
        for _ in 0..count {
            let shape = MAP_SOURCE.word(self, *p);
            let data = Asset::ShapeData
                + self.data16(Asset::Shapes + ((shape << 1) & 0x3fff) as u32) as u32;
            let mirror = (shape & 0x8000) >> 1;
            let high = |bit: u16| if shape & bit != 0 { 0xff00 } else { 0 };
            let z = (MAP_SOURCE.get(self, *p + 2) as i8 as u16) << 3;
            let x = (MAP_SOURCE.get(self, *p + 3) as u16 | high(0x2000)) << 2;
            let y = (MAP_SOURCE.get(self, *p + 4) as u16 | high(0x4000)) << 2;
            *p += 5;
            let depth = x.wrapping_add(y) >> 1;
            let row = 0x300u16.wrapping_sub(depth.wrapping_add(z)) >> 3;
            let row = (if row & 0x1000 != 0 { row | 0xe000 } else { row }) << 1;
            let column = y.wrapping_sub(x).wrapping_add(0x280) >> 3;
            let offset = self.data16(data + if mirror != 0 { 3 } else { 1 });
            let at = column.swap_bytes().wrapping_add(row).wrapping_add(offset);
            let depth = depth.wrapping_add(self.data16(data + 5));
            self.drawing_time(1500)?;
            let mut q = data + 8;
            for _ in 0..self.data8(data) {
                let picture = self.data16(q);
                let [low, high] = [2, 3].map(|i| self.data8(q + i) as u16);
                let shift = self.data8(q + 4) as u16;
                q += 5;
                let at = at.wrapping_add(low);
                let part = Part {
                    at: if mirror != 0 {
                        at.wrapping_sub(high << 8)
                    } else {
                        at.wrapping_add(high << 8)
                    },
                    depth: depth.wrapping_add(shift),
                    mirror: (picture & 0x8000) >> 1 ^ mirror,
                    palette: 0,
                    priority,
                };
                self.paint_part(picture, part, layer)?
            }
        }
        Ok(())
    }
    /// A picture is a grid of tiles. Depth comes with every tile, or once for
    /// each row.
    fn paint_part(&mut self, picture: u16, mut part: Part, layer: Buffer) -> Result {
        let entry = Asset::Pictures + (picture.wrapping_mul(3) & 0x7fff) as u32;
        let data = self.follow(entry);
        let size = self.data8(data) as u16;
        let kind = self.data8(data + 1) as u16;
        let start = if kind & 0x80 != 0 { 0x7ffe } else { 0 };
        self.set(Field::DepthStep(0), start);
        part.palette = self.palette_slot(kind & 0x7f) << 10;
        self.drawing_time(1780)?;
        let mut p = data + 2;
        let mut depth = part.depth;
        for _ in 0..=size & 15 {
            let mut at = part.at;
            for _ in 0..=size >> 4 {
                let step = self.get(Field::DepthStep(0)).wrapping_add(1);
                self.set(Field::DepthStep(0), step);
                if step < 0x8000 {
                    depth = part.depth.wrapping_add(self.data8(p) as u16);
                    p += 1
                }
                let tile = self.data16(p);
                p += 2;
                if (0x2000..0x8000).contains(&at) && at & 0x80 == 0 && tile != 0 {
                    self.paint_tile(tile ^ part.mirror, at, depth, &part, layer);
                    self.drawing_time(2400)?
                } else {
                    self.drawing_time(630)?
                }
                at = at.wrapping_add(2)
            }
            if self.get(Field::DepthStep(0)).wrapping_add(1) >= 0x8000 {
                self.set(Field::DepthStep(0), 0x7ffe)
            }
            part.at = if part.mirror == 0 {
                part.at.wrapping_add(0x100)
            } else {
                part.at.wrapping_sub(0x100)
            };
            self.drawing_time(200)?
        }
        Ok(())
    }
    /// Enter a tile into its cell, sorted by depth. The palette is that of the
    /// nearest layer.
    fn paint_tile(&mut self, tile: u16, at: u16, depth: u16, part: &Part, layer: Buffer) {
        let cell = ((at & 0xff00) >> 1 | at & 0x7f).wrapping_sub(0x1000);
        let group = ((cell & 0xfff8) >> 2) as u32;
        let mut depths = GROUPS.word(self, group);
        if depths >= 0x8000 {
            depths = self.get(GROUP_TOP);
            GROUPS.set_word(self, group, depths);
            self.set(GROUP_TOP, depths.wrapping_add(0x18));
            for i in [0, 6, 12, 18] {
                DEPTHS.set_word(self, depths as u32 + i, NONE)
            }
        }
        let z = depths.wrapping_add((cell & 6) * 3) as u32;
        let p = cell as u32;
        let old = layer.word(self, p);
        self.set(Field::Temp1(0), old);
        let mut key = [0; 3];
        let mut palette = part.palette;
        let slot;
        if old == 0 {
            DEPTHS.set_word(self, z + 2, NONE);
            slot = 0
        } else {
            let t = (old & 0x3ff) as u32 * 2;
            let mut count = 0;
            for (i, layer) in LAYERS.into_iter().enumerate() {
                let v = layer.word(self, t);
                if i > 0 && v == 0 {
                    break;
                }
                key[i] = v ^ old & 0xc000;
                count = i + 1
            }
            self.set(Field::Temp0(0), if count == 3 { 3 } else { 0 });
            // Layers lie from the farthest to the nearest.
            let above = (0..count)
                .find(|&i| depth >= DEPTHS.word(self, z + 2 * i as u32))
                .unwrap_or(count);
            if above < count {
                palette = old & 0x1c00
            }
            self.set(Field::Temp3(0), palette);
            if count == 3 {
                // The farthest layer drops out.
                if above == 0 {
                    return;
                }
                for i in 1..above {
                    key[i - 1] = key[i];
                    let v = DEPTHS.word(self, z + 2 * i as u32);
                    DEPTHS.set_word(self, z + 2 * i as u32 - 2, v)
                }
                slot = above - 1
            } else {
                for i in (above..2).rev() {
                    key[i + 1] = key[i];
                    let v = DEPTHS.word(self, z + 2 * i as u32);
                    DEPTHS.set_word(self, z + 2 * i as u32 + 2, v)
                }
                slot = above
            }
        }
        self.set(Field::Temp3(0), palette);
        DEPTHS.set_word(self, z + 2 * slot as u32, depth);
        key[slot] = tile;
        if old != 0 {
            self.drop_tile(old)
        }
        let v = self.combine(key) | palette | part.priority;
        layer.set_word(self, p, v)
    }
    /// Keep the layers of the back map apart as well, so that
    /// actors can be drawn between them.
    fn split_layers(&mut self) -> Result {
        let mut cell = 0x2ffeu32;
        for x in (0..0xc00).step_by(2).rev() {
            let group = GROUPS.word(self, x);
            if group >= 0x8000 {
                cell = cell.wrapping_sub(8);
                self.devices.elapse(150);
                continue;
            }
            for i in (0..4).rev() {
                let out = group as u32 + 6 * i;
                let v = BACK.word(self, cell);
                LAYERED.set_word(self, out, v & 0xc3ff);
                if v != 0 {
                    let turned = v & 0xc000;
                    self.set(Field::Temp3(0), turned);
                    let t = (v & 0x3ff) as u32 * 2;
                    let [middle, near] = [LAYERS[1], LAYERS[2]].map(|p| p.word(self, t));
                    if middle != 0 {
                        let near = if near != 0 { near ^ turned } else { 0 };
                        let v = self.combine([middle ^ turned, near, 0]);
                        LAYERED.set_word(self, out + 2, v);
                        if near != 0 {
                            let v = self.combine([near, 0, 0]);
                            LAYERED.set_word(self, out + 4, v)
                        }
                    }
                }
                cell = cell.wrapping_sub(2);
                self.drawing_time(290)?
            }
            self.set(Field::Temp2(0), 0)
        }
        self.drawing_time(500)
    }

    /// Bit planes of a tile, turned as its flags say.
    fn tile_planes(&mut self, tile: u16) -> Result<[[u8; 8]; 4]> {
        let key = tile & 0x3ffc;
        let within = (tile & 3) << 5;
        self.set(Field::CacheTile(0), key);
        self.set(Field::TileWithin(0), within);
        let mut before = NONE;
        let mut slot = self.get(Field::CacheHead(0));
        let known = loop {
            if CACHE_KEY.word(self, slot as u32) == key {
                break true;
            }
            let next = CACHE_NEXT.word(self, slot as u32);
            if next >= 0x8000 {
                break false;
            }
            before = slot;
            slot = next;
            self.devices.elapse(110)
        };
        self.set(Field::CacheBefore(0), before);
        if before < 0x8000 {
            // Move the entry to the front.
            let next = CACHE_NEXT.word(self, slot as u32);
            CACHE_NEXT.set_word(self, before as u32, next);
            let head = self.get(Field::CacheHead(0));
            CACHE_NEXT.set_word(self, slot as u32, head);
            self.set(Field::CacheHead(0), slot)
        }
        let at = slot << 6;
        self.set(Field::CacheEntry(0), at);
        if !known {
            CACHE_KEY.set_word(self, slot as u32, key);
            let block = self.data16(Asset::TileBlocks + (key >> 1) as u32) as u32;
            let bank = (key >> 10) as u32;
            self.unpack(
                Asset::TileData + (bank << 16 | block),
                CACHE.at(at as u32),
                Some(128),
            )?
        }
        let base = at as u32 + within as u32;
        let mut planes = [[0; 8]; 4];
        for (i, plane) in planes.iter_mut().enumerate() {
            for (row, byte) in plane.iter_mut().enumerate() {
                let row = if tile >= 0x8000 { 7 - row } else { row };
                let v = CACHE.get(self, base + (8 * i + row) as u32);
                *byte = if tile & 0x4000 != 0 {
                    v.reverse_bits()
                } else {
                    v
                }
            }
        }
        Ok(planes)
    }
    /// Draw every combined tile into video memory.
    pub(crate) fn draw_tiles(&mut self, mut sources: Option<&mut [TileSources]>) -> Result {
        self.set(Field::CacheHead(0), 0);
        for i in (0..0x80u32).step_by(2) {
            CACHE_KEY.set_word(self, i, NONE);
            CACHE_NEXT.set_word(self, i, i as u16 + 2)
        }
        CACHE_NEXT.set_word(self, 0x7e, NONE);
        self.devices.graphics_cost(4);
        for t in (0..0x800).step_by(2) {
            let mut planes = [[0; 8]; 4];
            if TILE_USES.word(self, t) < 0x8000 {
                for (i, layer) in LAYERS.into_iter().enumerate() {
                    let tile = layer.word(self, t);
                    if i > 0 && tile == 0 {
                        break;
                    }
                    let over = self.tile_planes(tile)?;
                    // Use the very same flipped ink as the compositor. Transparent
                    // pixels of a wall or kerb leave the road beneath it exposed.
                    if let Some(tiles) = &mut sources {
                        let source = &mut tiles[t as usize / 2];
                        source.top = tile;
                        for row in 0..8 {
                            let ink = over.iter().fold(0, |mask, plane| mask | plane[row]);
                            for x in 0..8 {
                                if ink & (0x80 >> x) != 0 {
                                    source.pixels[row * 8 + x] = tile;
                                }
                            }
                        }
                    }
                    for row in 0..8 {
                        let mask = if i == 0 {
                            255
                        } else {
                            over.iter().fold(0, |m, plane| m | plane[row])
                        };
                        for (plane, new) in planes.iter_mut().zip(&over) {
                            plane[row] = plane[row] & !mask | new[row]
                        }
                    }
                    self.drawing_time(match (i, tile & 0x4000) {
                        (0, 0) => 4620,
                        (0, _) => 6630,
                        (_, 0) => 3120,
                        _ => 6940,
                    })?
                }
                for (i, &v) in planes.iter().flatten().enumerate() {
                    PLANES.set(self, i as u32, v)
                }
            }
            let tile: [u8; 32] = std::array::from_fn(|i| planes[(i / 16) * 2 + i % 2][i / 2 % 8]);
            self.devices.graphics_cost(32);
            crate::devices::video::tiles(&mut self.devices, 0x1000 + t as u16 * 8, &tile);
            self.set(Field::Local7(0), t as u16);
            self.drawing_time(455)?
        }
        Ok(())
    }
}
