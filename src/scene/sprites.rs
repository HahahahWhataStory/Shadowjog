//! Isometric projection, depth ordering and foreground occlusion.
//! The game builds a packed list of sprite parts for the next frame.
//! Drawing times are fitted against the original in eight scenes.
use crate::Game;
use crate::Result;
use crate::assets::Place;
use crate::devices::picture::{MARGIN, WIDTH};
use crate::state::tables::*;
use crate::state::{Field, Ref};

impl Game<'_> {
    // Two passes, no more. Equal depths keep their old order.
    fn sort_pair(&mut self, offset: u32) -> Result {
        let first = self.get(Field::Active(offset)) as u32;
        let second = self.get(Field::Active(offset + 2)) as u32;
        let mut a = self.get(Field::Depth(first));
        let mut b = self.get(Field::Depth(second));
        let front = self.get(Field::DepthOrder(first));
        let back = self.get(Field::DepthOrder(second));
        if front | back != 0 {
            let adjust_back = back >= 0x8000;
            let mode = if adjust_back {
                back & 0x7fff
            } else {
                front & 0x7fff
            };
            let axis = if matches!(mode, 1 | 4) {
                Field::Y
            } else {
                Field::X
            };
            let less = self.get(axis(first)) < self.get(axis(second));
            let add = if adjust_back {
                matches!(mode, 1 | 2) == less
            } else {
                matches!(mode, 3 | 4) == less
            };
            if add {
                if adjust_back {
                    b = b.wrapping_add(self.get(Field::DepthOffset(second)))
                } else {
                    a = a.wrapping_add(self.get(Field::DepthOffset(first)))
                }
            }
        }
        if a < b {
            self.set(Field::Active(offset), second as u16);
            self.set(Field::Active(offset + 2), first as u16)
        }
        self.drawing_time(355)
    }
    fn sprite_palette(&mut self, actor: u32) -> u16 {
        let palette = self.get(Field::Palette(actor)) << 1;
        let owner = Field::PaletteSlot(palette as u32);
        let slot = self.get(owner);
        if slot < 0x8000 {
            return slot;
        }
        let slot = self.get(Field::PaletteCount(0));
        self.set(owner, slot);
        self.set(Field::PaletteQueue(slot as u32), palette);
        self.set(Field::PaletteCount(0), slot + 2);
        slot
    }
    pub(crate) fn build_sprites(&mut self) -> Result {
        let last = self.get(Field::LastActor(0));
        let size = if last >= 0x8000 { 0 } else { last as u32 + 2 };
        if size > 2 {
            for i in (0..size - 2)
                .step_by(2)
                .rev()
                .chain((2..size - 2).step_by(2))
            {
                self.sort_pair(i)?
            }
        }
        self.set(Field::PaletteCount(0), 0);
        for i in (0..140).step_by(2) {
            self.set(Field::PaletteSlot(i), 0xffff)
        }
        for i in (0..32).step_by(2) {
            SPRITES_HIGH.set_word(self, i, 0xaaaa)
        }
        let player = self.get(Field::Player(0));
        if player < 0x8000 {
            self.sprite_palette(player as u32);
        }
        self.set(Field::SpriteOutput(0), 4);
        self.beside.clear();
        let list = self.host.wide();
        let mut reflect = false;
        if let Some(scripts) = &self.scripts {
            self.devices.change_map(|map| {
                reflect = map.sources.is_some() && scripts.effects.has(map.scene_id, map.map_id);
            });
        }
        let mut actors = Vec::new();
        self.drawing_time(2600)?;
        for i in (0..size).step_by(2).rev() {
            let actor = self.get(Field::Active(i)) as u32;
            let frame = self.get(Field::AnimationFrame(actor));
            self.drawing_time(195)?;
            if self.get(Field::Flags(actor)) & 128 == 0 && frame != 0 {
                // Read off the clock, which must not depend on the port.
                let slot = if list {
                    self.at_once(|g| Ok(g.get(Field::SpriteOutput(0)) / 4))?
                } else {
                    0
                };
                self.project_sprite(actor, frame)?;
                if list || reflect {
                    self.at_once(|g| {
                        if list {
                            g.beside_screen(actor, frame, slot.into());
                        }
                        if reflect {
                            actors.extend(g.actor_parts(actor, frame, true));
                        }
                        Ok(())
                    })?
                }
            }
        }
        let used = self.get(Field::SpriteOutput(0)) as u32;
        for offset in (used..512).step_by(4) {
            SPRITES.set(self, offset + 1, 0xf0)
        }
        self.drawing_time(2400)?;
        if reflect {
            self.devices.change_map(|map| map.actors = actors);
        }
        let ready = self.get(Field::SpritesPending(0));
        self.set(Field::SpritesPending(0), ready.wrapping_add(1));
        Ok(())
    }
    fn project_sprite(&mut self, a: u32, frame: u16) -> Result {
        let data = Place::frame(frame);
        self.set(Field::DrawnActor(0), a as u16);
        self.set(Field::DrawnStatus(0), 0);
        self.set_place(Ref::Picture, data);
        let layout = self.rom.at(data);
        let (cols, rows) = ((layout[2] & 15) as u16, (layout[2] >> 4) as u16);
        let flags = self.get(Field::Flags(a)) & 0xf5fb;
        self.set(Field::Flags(a), flags);
        let palette = self.sprite_palette(a);
        self.set(Field::Local9(0), palette);
        let depth = self.get(Field::Depth(a));
        let wy = ((0xc00i32 - depth as i32 - self.get(Field::Z(a)) as i32 - 2 * layout[1] as i32)
            as i16
            >> 2) as u16;
        let scroll_y = self.get(Field::ScrollY(0)) / 4;
        let sy = wy.wrapping_sub(scroll_y);
        self.set(Field::Temp3(0), scroll_y);
        self.drawing_time(2010)?;
        if (sy as i16) >= 216 {
            self.set(Field::Flags(a), flags | 0x800);
            return Ok(());
        }
        let wx = ((0x600i32 + self.get(Field::Y(a)) as i32
            - self.get(Field::X(a)) as i32
            - 2 * layout[0] as i32) as i16
            >> 2) as u16;
        let scroll_x = self.get(Field::ScrollX(0)) / 4;
        self.set(Field::Temp2(0), scroll_x);
        let sx = wx.wrapping_sub(scroll_x);
        if sx as i16 >= 248
            || sy.wrapping_add(16 * rows + 8) >= 0x8000
            || sx.wrapping_add(16 * cols + 8) >= 0x8000
        {
            // In a wide picture, whoever is beside the original's screen can
            // also shoot and be shot at.
            let end = (sx as i16 as i32) + 16 * cols as i32;
            let seen = self.host.mouse.sides
                && sy.wrapping_add(16 * rows + 8) < 0x8000
                && (sx as i16 as i32) < WIDTH as i32 + MARGIN
                && end > -MARGIN;
            let on_screen = if seen { 4 } else { 0 };
            self.set(Field::Flags(a), flags | 0x800 | on_screen);
            return Ok(());
        }
        let tile = self.get(Field::FirstSprite(a));
        for (addr, v) in [
            (Field::Local0(0), sx),
            (Field::Local1(0), sy),
            (Field::Local2(0), sy),
            (Field::Local8(0), tile),
            (Field::Local5(0), cols),
            (Field::Local6(0), rows),
        ] {
            self.set(addr, v)
        }
        let layer = self.get(Field::Layer(a));
        let mut status = 4;
        if layer == 0 {
            status |= self.occlusion(wx, wy, cols, rows, depth / 4)?;
        } else {
            let priority = if layer >= 0x8000 {
                status |= 0x200;
                48
            } else {
                32
            };
            for i in 0..cols * rows {
                PRIORITY.set_word(self, 2 * i as u32, priority)
            }
            self.drawing_time(1030 * (cols * rows) as u64)?
        }
        self.set(Field::DrawnStatus(0), status);
        self.paint_actor()?;
        let bits = match status & 3 {
            2 => 0x200,
            3 => 0x800,
            _ => 0,
        };
        self.set(Field::Flags(a), flags | (status & !3) | bits);
        Ok(())
    }
    // A background cell may have up to three layers at different depths.
    // Mark the actor tile as foreground when any quadrant needs it and
    // restore the covering scenery with small sprites where appropriate.
    fn occlusion(&mut self, x: u16, y: u16, cols: u16, rows: u16, depth: u16) -> Result<u16> {
        let extra_x = u16::from(x & 7 != 0);
        let extra_y = u16::from(y & 7 != 0);
        let sx = (x & !7).wrapping_sub(self.get(Field::Temp2(0)));
        let sy = (y & !7).wrapping_sub(self.get(Field::Temp3(0)));
        self.set(Field::Temp1(0), sy);
        let mut result = 0;
        let start = ((x & !7) << 2) | (((y & !31) as i16 >> 4) as u16);
        let height = rows * 2 + extra_y;
        let stride = ((2 * height) & !31) + 32;
        for col in 0..cols * 2 + extra_x {
            for row in 0..height {
                let line = (y & 31) / 8 + row;
                let key = start.wrapping_add(32 * col + 2 * (line / 4));
                let base = GROUPS.word(self, key as u32);
                let mut front = 0;
                let mut tile = 0;
                if base < 0x8000 {
                    let p = base as u32 + 6 * (line % 4) as u32;
                    let first = DEPTHS.word(self, p);
                    if first < 0x8000 {
                        if first < depth {
                            tile = LAYERED.word(self, p);
                            result |= 1
                        } else {
                            front = 0xffff;
                            let mut found = false;
                            for i in [2, 4] {
                                let next = DEPTHS.word(self, p + i);
                                if next >= 0x8000 {
                                    break;
                                }
                                if next < depth {
                                    tile = LAYERED.word(self, p + i);
                                    found = true;
                                    break;
                                }
                            }
                            if !found {
                                result |= 2
                            }
                        }
                    }
                }
                let offset = (stride * col + row * 2) as u32;
                PRIORITY.set_word(self, offset, front);
                FOREGROUND.set_word(self, offset, tile);
                self.drawing_time(489)?
            }
        }
        for col in 0..cols {
            for row in 0..rows {
                let mut cells = Vec::with_capacity(9);
                for dx in 0..=1 + extra_x {
                    for dy in 0..=1 + extra_y {
                        let offset = 64 * col + 4 * row + 32 * dx + 2 * dy;
                        cells.push((
                            offset as u32,
                            sx.wrapping_add(col * 16 + dx * 8),
                            sy.wrapping_add(row * 16 + dy * 8),
                        ))
                    }
                }
                let priority = if cells.iter().any(|&(p, _, _)| PRIORITY.word(self, p) != 0) {
                    result |= 0x800;
                    self.set(Field::Temp0(0), sy.wrapping_add(row * 16));
                    // The aligned 2x2 case emits the right pair bottom first.
                    if cells.len() == 4 {
                        cells.swap(2, 3)
                    }
                    let origin = cells[0].0;
                    for (p, x, y) in cells {
                        self.scenery_tile(origin, p, x, y)
                    }
                    48
                } else {
                    32
                };
                PRIORITY.set_word(self, 2 * (col * rows + row) as u32, priority);
                self.drawing_time(395)?
            }
        }
        Ok(result)
    }
    fn scenery_tile(&mut self, origin: u32, p: u32, x: u16, y: u16) {
        let tile = FOREGROUND.word(self, p);
        let slot = self.get(Field::SpriteOutput(0)) as u32;
        if tile == 0 || slot >= 512 {
            return;
        }
        SPRITES.set_word(self, slot + 2, tile | 256);
        // The entry of the block itself is cleared. Y stays at the block origin.
        FOREGROUND.set_word(self, origin, 0);
        if x >= 248 || y >= 216 {
            return;
        }
        SPRITES.set_word(
            self,
            slot,
            u16::from_le_bytes([x as u8, (y as u8).wrapping_sub(1)]),
        );
        self.set(Field::SpriteOutput(0), slot as u16 + 4);
        let bank = slot / 16;
        let bits = SPRITES_HIGH.get(self, bank);
        SPRITES_HIGH.set(self, bank, bits & !(2 << ((slot / 2) & 6)))
    }
}
