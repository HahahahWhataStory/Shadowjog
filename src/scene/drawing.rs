//! Variable-width glyphs and rectangular actor sprite grids.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::state::tables::{LINE, PRIORITY, SPRITES, SPRITES_HIGH};
use crate::state::{Field, Ref, WORK};

impl Game<'_> {
    // Each row spans the current tile and the next tile.
    pub(crate) fn draw_glyph(&mut self, code: u8) -> Result {
        let code = code as usize;
        let style = self.low(WORK[4]);
        let width =
            self.rom.at(Asset::LetterWidths + code)[0] as u16 + u16::from(style & 0x68 != 0);
        let offset = self.get(WORK[7]);
        let cursor = self.get(WORK[3]);
        let mask = self.rom.u16(Asset::LetterMasks + width as usize * 2);
        let glyph = self.rom.at(Asset::Letters + code * 8);
        for (row, &ink) in glyph[..8].iter().enumerate() {
            let mut ink = if style & 8 != 0 {
                ink | (ink << 1)
            } else {
                ink
            };
            let shift = match style & 0x60 {
                0x60 => row % 2 != 0,
                0x20 => row >= 3,
                0x40 => row < 3,
                _ => false,
            };
            if shift {
                ink <<= 1
            }
            if style & 16 != 0 && row == 7 && code != 32 {
                ink = 255
            }
            if row == 7 {
                self.set(WORK[6], ink as u16)
            }
            let aligned = (ink as u16).wrapping_shl(16u16.wrapping_sub(width) as u32);
            let pixels = (aligned ^ mask).checked_shr(offset as u32).unwrap_or(0);
            let dest = cursor as u32 + row as u32 * 2;
            let old = LINE.get(self, dest);
            LINE.set_word(self, dest, 0xff00 | (pixels >> 8) | old as u16);
            LINE.set_word(self, dest + 16, 0xff00 | (pixels & 255))
        }
        self.set_low(WORK[5], 255);
        let next = offset + width;
        let remaining = self.get(WORK[2]).wrapping_sub(width);
        self.set(WORK[2], remaining);
        self.set(WORK[3], cursor + if next >= 8 { 16 } else { 0 });
        self.set(WORK[7], next & 7);
        self.set(WORK[8], width);
        self.drawing_time(8850 + offset as u64 * 352 + 8u16.saturating_sub(width) as u64 * 530)
    }

    // Each nonempty cell consumes a link from the actor's tile
    // chain, even when clipped. The first sprite is the cursor.
    pub(crate) fn paint_actor(&mut self) -> Result {
        let data = self.place(Ref::Picture);
        let x = self.get(Field::Local0(0));
        let y = self.get(Field::Local1(0));
        let cols = self.get(Field::Local5(0));
        let rows = self.get(Field::Local6(0));
        let mut tile = self.get(Field::Local8(0));
        let attributes = self.low(Field::Local9(0));
        let mut output = self.get(Field::SpriteOutput(0));
        let mut index = 3u16;
        if rows == 0 || cols == 0 || rows as u32 * cols as u32 > 1024 {
            return Err(format!("invalid sprite grid {cols}x{rows}"));
        }
        for col in 0..cols {
            let sx = x.wrapping_add(col * 16);
            for row in 0..rows {
                let sy = y.wrapping_add(row * 16);
                let layout = self.data8(data + index as u32);
                let visible = (-8..248).contains(&(sx as i16)) && (-8..216).contains(&(sy as i16));
                let mut cost = 362;
                if layout & 32 == 0 && (!visible || output < 512) {
                    if visible {
                        let priority = PRIORITY.get(self, 2 * (index as u32 - 3));
                        let addr = output as u32;
                        SPRITES.set_word(
                            self,
                            addr,
                            u16::from_le_bytes([sx as u8, (sy as u8).wrapping_sub(1)]),
                        );
                        SPRITES.set_word(
                            self,
                            addr + 2,
                            u16::from_le_bytes([tile as u8, layout & 192 | attributes | priority]),
                        );
                        if sx >= 0x8000 {
                            let hi = output as u32 / 16;
                            let bits = SPRITES_HIGH.get(self, hi);
                            SPRITES_HIGH.set(self, hi, bits | (1 << ((output / 2) & 6)))
                        }
                        output += 4;
                        cost += 464;
                    }
                    tile = self.get(Field::SpriteLink(tile as u32))
                }
                index += 1;
                self.drawing_time(cost)?
            }
        }
        self.set(Field::SpriteOutput(0), output);
        self.set(Field::Local8(0), tile);
        self.set(Field::Local0(0), x.wrapping_add((cols - 1) * 16));
        self.set(Field::Local2(0), y.wrapping_add((rows - 1) * 16));
        self.set(Field::Local5(0), 0);
        self.set(Field::Local7(0), 0);
        self.devices.fast_work = true;
        Ok(())
    }
}
