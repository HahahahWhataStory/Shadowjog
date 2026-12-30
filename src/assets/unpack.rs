//! Unpacking an asset during play, at the speed of the original. A block starts
//! with its unpacked size and the offset of the bit stream. Whole bytes follow.
//! Runs of literals alternate with copies of earlier output.
use crate::Game;
use crate::Result;
use crate::assets::Place;
use crate::state::tables::Buffer;

struct Bits {
    block: Place,
    next: u16,
    left: u16,
    word: u16,
    read: u64,
}
impl Bits {
    fn bit(&mut self, g: &mut Game) -> bool {
        self.left = self.left.wrapping_sub(1);
        if self.left >= 0x8000 {
            self.left = 15;
            self.word = g.data16(self.block + self.next as u32).swap_bytes();
            self.next = self.next.wrapping_add(2)
        }
        let bit = self.word >= 0x8000;
        self.word <<= 1;
        self.read += 1;
        bit
    }
    /// A number from 1 up. Each digit after the first follows a zero bit.
    fn number(&mut self, g: &mut Game) -> u16 {
        let mut n = 1u16;
        while !self.bit(g) {
            n = n << 1 | self.bit(g) as u16
        }
        n
    }
}
impl Game<'_> {
    /// Unpack a block. Without a limit it goes on for the size stored in it.
    pub(crate) fn unpack(
        &mut self,
        block: impl Into<Place>,
        dest: Buffer,
        limit: Option<u16>,
    ) -> Result {
        let block = block.into();
        let size = match limit {
            Some(size) => size,
            None => self.data16(block),
        };
        let start = self.data16(block + 2).wrapping_add(2);
        let mut bits = Bits {
            block,
            next: start,
            left: 0,
            word: 0,
            read: 0,
        };
        let mut literal = 4u16;
        let mut out = 0u16;
        let mut done = 0u16;
        let mut run;
        let mut copy = false;
        loop {
            if copy {
                // Offsets are counted from the start of the output, with as
                // many bits as the amount written so far needs.
                let width = 16 - done.leading_zeros();
                let mut offset = 0u16;
                for _ in 0..width {
                    offset = offset << 1 | bits.bit(self) as u16
                }
                let mut source = offset;
                run = bits.number(self).wrapping_add(1);
                for _ in 0..=run {
                    let b = dest.get(self, source as u32);
                    dest.set(self, out as u32, b);
                    source = source.wrapping_add(1);
                    out = out.wrapping_add(1)
                }
                done = done.wrapping_add(run).wrapping_add(1);
                self.drawing_time(800 + 23 * run as u64)?
            } else {
                run = bits.number(self);
                for _ in 0..run {
                    let b = self.data8(block + literal as u32);
                    dest.set(self, out as u32, b);
                    literal = literal.wrapping_add(1);
                    out = out.wrapping_add(1)
                }
                done = done.wrapping_add(run);
                self.devices.elapse(16);
                self.drawing_time(800 + 46 * run as u64)?
            }
            let count = std::mem::take(&mut bits.read);
            self.drawing_time(230 * count)?;
            if done >= size {
                break;
            }
            copy = !copy || bits.bit(self)
        }
        // The original keeps eleven words of its progress.
        self.devices.elapse(11 * 16);
        Ok(())
    }
}
