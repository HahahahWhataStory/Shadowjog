//! What a wide picture shows beside the game's own screen: the rest of the
//! scene's map, and the actors on it. The game goes on as if its screen had
//! 256 columns. Nothing here changes its state.
use crate::Game;
use crate::Result;
use crate::assets::Place;
use crate::devices::picture::{MARGIN, Map, REFLECTION_TOP, Sprite, WIDTH};
use crate::state::Field;
use crate::state::tables::*;
use std::collections::BTreeSet;

/// Columns and rows of the map, in tiles.
pub const COLUMNS: usize = 96;
pub const ROWS: usize = 64;
const NONE: u16 = 0x8000;

/// Where an actor's picture lies on the map, and how far away.
struct Spot {
    x: i32,
    y: i32,
    depth: u16,
}
impl Game<'_> {
    /// Keep a copy of the map that was just drawn. The next scene is unpacked
    /// over it while this one still fades out.
    pub(crate) fn keep_map(&mut self, level: Option<Vec<u16>>) -> Result {
        self.at_once(|g| {
            // Map $63 also contains a playable street (scene $002). The runner
            // credits, Caryards walk and game over use its empty corner.
            // Drop the previous view for the entire scene, including fades
            // and gaps between messages.
            if matches!(g.get(Field::Scene(0)), 0x0f0 | 0x141 | 0x15a) {
                g.devices.show_map(None);
                return Ok(());
            }
            let cells = level
                .unwrap_or_else(|| {
                    crate::assets::levels::expand(u16::MAX, &crate::assets::levels::cells(g))
                })
                .into();
            let camera = [Field::ScrollX(0), Field::ScrollY(0)].map(|p| i32::from(g.get(p) >> 2));
            let scene_id = g.get(Field::Scene(0));
            let sources = g
                .scripts
                .as_ref()
                .is_some_and(|s| s.effects.has(scene_id, g.map_id))
                .then(|| {
                    (0..1024)
                        .map(|i| {
                            [TILE_NEAR, TILE_MIDDLE, TILE_FAR]
                                .into_iter()
                                .map(|layer| layer.word(g, 2 * i))
                                .find(|&tile| tile != 0)
                                .unwrap_or(0)
                                & 0x3fff
                        })
                        .collect()
                });
            g.devices.show_map(Some(Map {
                map_id: g.map_id,
                sources,
                scene_id,
                effect: None,
                cells,
                camera,
                covered: false,
                sprites: vec![],
                actors: vec![],
            }));
            Ok(())
        })
    }

    /// Whether windows fill the screen, as in conversations and the character
    /// menu. Their borders are in the outermost columns, on every row.
    pub(crate) fn screen_covered(&mut self) -> bool {
        (1..27).all(|row| {
            [1, 30].iter().all(|column| {
                let cell = SCREEN.word(self, 2 * (32 * row + column));
                (1..=3).contains(&(cell & 0x3ff))
            })
        })
    }
    /// List the parts of an actor that project_sprite leaves out at the left
    /// and right. They go before the game's sprite with the number `slot`.
    pub(crate) fn beside_screen(&mut self, a: u32, frame: u16, slot: u32) {
        let parts = self.actor_parts(a, frame, false);
        self.beside.extend(parts.into_iter().map(|s| (slot, s)))
    }
    /// Either the missing sides, or the whole actor for the UI-free reflection image.
    pub(crate) fn actor_parts(&mut self, a: u32, frame: u16, whole: bool) -> Vec<Sprite> {
        let data = Place::frame(frame);
        let layout = self.rom.at(data);
        let (cols, rows) = ((layout[2] & 15) as i32, (layout[2] >> 4) as i32);
        let [px, py, depth, z] =
            [Field::X(a), Field::Y(a), Field::Depth(a), Field::Z(a)].map(|p| self.get(p) as i32);
        // The same sums as in project_sprite, which wrap at 16 bits.
        let place = Spot {
            x: ((0x600 + py - px - 2 * layout[0] as i32) as i16 >> 2) as i32,
            y: ((0xc00 - depth - z - 2 * layout[1] as i32) as i16 >> 2) as i32,
            depth: depth as u16 / 4,
        };
        let scroll = [Field::ScrollX(0), Field::ScrollY(0)].map(|p| self.get(p) as i32 / 4);
        let palette = self.get(Field::Palette(a)) << 1;
        let palette = self.get(Field::PaletteSlot(palette as u32)) as u8;
        let layer = self.get(Field::Layer(a));
        let mut tile = self.get(Field::FirstSprite(a));
        let visible = |x: i32, y: i32| {
            if whole {
                (-MARGIN - 16..WIDTH as i32 + MARGIN).contains(&x)
                    && (-REFLECTION_TOP - 16..224).contains(&y)
            } else {
                !(-8..248).contains(&x)
                    && (-MARGIN - 16..WIDTH as i32 + MARGIN).contains(&x)
                    && (-8..216).contains(&y)
            }
        };
        let (mut bodies, mut covers) = (vec![], BTreeSet::new());
        for i in 0..cols * rows {
            let look = layout[3 + i as usize];
            if look & 32 != 0 {
                continue;
            }
            let link = tile;
            tile = self.get(Field::SpriteLink(link as u32));
            let (col, row) = (i / rows, i % rows);
            let x = place.x - scroll[0] + 16 * col;
            let y = place.y - scroll[1] + 16 * row;
            if !visible(x, y) {
                continue;
            }
            let near = match layer {
                0 => self.covered(&place, [2 * col, 2 * row], &mut covers),
                _ => layer >= 0x8000,
            };
            let priority = if near { 48 } else { 32 };
            let look = [link as u8, look & 192 | palette | priority];
            bodies.push((x, y, 16, u16::from_le_bytes(look)))
        }
        // Scenery in front of the actor. These sprites are behind the map, but
        // first in the list, so the map shows where they are.
        let covers = covers.into_iter().filter_map(|(column, row, tile)| {
            let [x, y] = [8 * column - scroll[0], 8 * row - scroll[1]];
            (if whole {
                visible(x, y)
            } else {
                !(0..248).contains(&x) && (0..216).contains(&y)
            })
            .then_some((x, y, 8, tile | 256))
        });
        let parts = covers.chain(bodies).map(|(x, y, size, look)| Sprite {
            x,
            y: y - 1,
            size,
            look: look as u32,
            // Set when the picture is taken.
            rank: 0,
            shader: 0,
        });
        parts.collect()
    }
    /// On the screen, the parts are those that the game has just listed.
    /// Whether any scenery is in front of a block of an actor's picture, as in
    /// occlusion. Adds the tiles that have to be put before it.
    fn covered(
        &mut self,
        place: &Spot,
        [col, row]: [i32; 2],
        covers: &mut BTreeSet<(i32, i32, u16)>,
    ) -> bool {
        let mut near = false;
        let mut tiles = vec![];
        for x in 0..=1 + i32::from(place.x & 7 != 0) {
            for y in 0..=1 + i32::from(place.y & 7 != 0) {
                let (x, y) = ((place.x >> 3) + col + x, (place.y >> 3) + row + y);
                if !(0..COLUMNS as i32).contains(&x) || !(0..ROWS as i32).contains(&y) {
                    continue;
                }
                let group = GROUPS.word(self, (32 * x + y / 4 * 2) as u32);
                if group >= NONE {
                    continue;
                }
                let p = group as u32 + 6 * (y % 4) as u32;
                // From the farthest layer to the nearest.
                let layers: Vec<_> = (0..3)
                    .map(|i| DEPTHS.word(self, p + 2 * i))
                    .take_while(|&d| d < NONE)
                    .collect();
                near |= layers.first().is_some_and(|&d| d >= place.depth);
                if let Some(i) = layers.iter().position(|&d| d < place.depth) {
                    let tile = LAYERED.word(self, p + 2 * i as u32);
                    if tile != 0 {
                        tiles.push((x, y, tile))
                    }
                }
            }
        }
        if near {
            covers.extend(tiles)
        }
        near
    }
}
