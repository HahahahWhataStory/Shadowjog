//! Poses and their frames, for each direction. An actor holds a linked list of
//! tile slots for the parts of its frame.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::state::Field;

/// What the original reads where there is nothing.
const BANK: u8 = 0x8c;
/// Scratch variables in the order in which a missing pose runs into them.
const SCRATCH: [(u32, Field); 40] = [
    (0x00, Field::Argument(0)),
    (0x02, Field::Argument(2)),
    (0x04, Field::Argument(4)),
    (0x06, Field::Argument(6)),
    (0x08, Field::Argument(8)),
    (0x0a, Field::Argument(10)),
    (0x0c, Field::Argument(12)),
    (0x0e, Field::Argument(14)),
    (0x11, Field::Local0(0)),
    (0x14, Field::Local1(0)),
    (0x17, Field::Local2(0)),
    (0x1a, Field::Local3(0)),
    (0x1d, Field::Local4(0)),
    (0x20, Field::Local5(0)),
    (0x23, Field::Local6(0)),
    (0x26, Field::Local7(0)),
    (0x29, Field::Local8(0)),
    (0x2c, Field::Local9(0)),
    (0x34, Field::TextPointer(0)),
    (0x36, Field::TextBank(0)),
    (0x3e, Field::MovingActor(0)),
    (0x40, Field::AnimationBank(0)),
    (0x5f, Field::Temp0(0)),
    (0x62, Field::Temp1(0)),
    (0x65, Field::Temp2(0)),
    (0x68, Field::Temp3(0)),
    (0x6b, Field::Temp4(0)),
    (0xa0, Field::NextLink(0)),
    (0xa2, Field::Work0(0)),
    (0xa5, Field::Work1(0)),
    (0xa8, Field::Work2(0)),
    (0xab, Field::Work3(0)),
    (0xae, Field::Work4(0)),
    (0xb1, Field::Work5(0)),
    (0xb4, Field::Work6(0)),
    (0xb7, Field::Work7(0)),
    (0xba, Field::Work8(0)),
    (0xbd, Field::Work9(0)),
    (0xc0, Field::Work10(0)),
    (0xc3, Field::Work11(0)),
];

impl Game<'_> {
    /// A byte of animation data. A few scenes ask for poses their actors do not
    /// have. The original then takes its own scratch variables for a pose, or
    /// `BANK`, and the actor shows the result.
    pub(crate) fn pose_byte(&mut self, at: u32) -> u8 {
        match at & 0xffff {
            0x8000.. => self.rom.at(Asset::PoseData + at)[0],
            place @ 0..0x2000 => {
                let found = SCRATCH.iter().find(|(at, _)| place.wrapping_sub(*at) < 2);
                match found {
                    Some(&(at, field)) if place == at => self.low(field),
                    Some(&(_, field)) => self.high(field),
                    None => {
                        self.devices.elapse(8);
                        0
                    }
                }
            }
            _ => BANK + (at >> 16) as u8,
        }
    }
    pub(crate) fn pose_word(&mut self, at: u32) -> u16 {
        u16::from_le_bytes([self.pose_byte(at), self.pose_byte(at + 1)])
    }
    /// Where a pose's header is, and the carry left behind.
    /// The original adds without clearing carry, so a negative pose number
    /// reads the table one byte off.
    pub(crate) fn pose_header(&mut self, kind: u16, pose: u16) -> (u16, bool) {
        let table = self.rom.u16(Asset::Poses + 2 * kind as usize);
        let sum = (pose << 1) as u32 + table as u32 + u32::from(pose >= 0x8000);
        let header = self.pose_word(sum & 0xffff);
        (header, sum > 0xffff)
    }
    pub(crate) fn set_pose(&mut self, a: u32, pose: u16) -> Result {
        if self.get(Field::Pose(a)) == pose {
            return Ok(());
        }
        let kind = self.get(Field::Kind(a));
        let (offset, carry) = self.pose_header(kind, pose);
        let sequence = offset.wrapping_add(8 + u16::from(carry));
        // A pointer to nowhere can point at these pointers themselves.
        for (p, v) in [
            (2, BANK as u16),
            (6, BANK as u16),
            (10, BANK as u16),
            (4, offset),
            (8, sequence),
        ] {
            self.set(Field::Argument(p), v)
        }
        let header: [u8; 8] = std::array::from_fn(|i| self.pose_byte(offset as u32 + i as u32));
        let direction = self.get(Field::Facing(a));
        self.set(Field::Pose(a), pose);
        self.set(Field::Sequence(a), sequence);
        let cursor = self.pose_byte(sequence as u32 + direction as u32);
        self.set(Field::Cursor(a), cursor as u16);
        self.set(Field::Period(a), header[0] as u16);
        self.set(Field::Repeat(a), (header[1] ^ 128) as u16);
        self.set(Field::Left(a), 1);
        self.set(Field::Palette(a), header[2] as u16);
        for (i, p) in [
            Field::BoundLeft,
            Field::BoundRight,
            Field::BoundTop,
            Field::BoundBottom,
        ]
        .into_iter()
        .enumerate()
        {
            self.set(p(a), header[i + 3] as i8 as u16)
        }
        self.set(Field::ActorHeight(a), header[7] as u16);
        self.set(Field::Phase(a), 128);
        self.set(Field::Pending(a), 0xffff);
        self.drawing_time(2180)
    }
    pub(crate) fn face(&mut self, a: u32, direction: u16) -> Result {
        self.turn_to(a, direction).map(|_| ())
    }
    /// True if the pose started again.
    pub(crate) fn turn_to(&mut self, a: u32, direction: u16) -> Result<bool> {
        let old = self.get(Field::Facing(a));
        if old == direction {
            return Ok(false);
        }
        self.set(Field::Facing(a), direction);
        if !(1..128).contains(&self.get(Field::Repeat(a))) {
            let pose = self.get(Field::Pose(a));
            if pose != 0xffff {
                self.set(Field::Pose(a), 0xffff);
                self.set_pose(a, pose & 0x7fff)?;
                return Ok(true);
            }
        } else {
            let table = self.get(Field::Sequence(a)) as u32;
            let [before, after] = [old, direction].map(|d| self.pose_byte(table + d as u32));
            let cursor = self.get(Field::Cursor(a));
            let adjusted = (cursor as u8).wrapping_sub(before).wrapping_add(after);
            self.set(Field::Cursor(a), cursor & 0xff00 | adjusted as u16);
            self.set(Field::Phase(a), 128);
            self.set(Field::Pending(a), 0xffff)
        }
        Ok(false)
    }
    fn resize_tiles(&mut self, a: u32, needed: u16) -> bool {
        let current = self.get(Field::SpriteCount(a));
        if current == needed {
            return true;
        }
        let free = self.get(Field::FreeSprites(0));
        if needed > current && needed - current >= free {
            return false;
        }
        let (from, to) = if needed > current {
            (Field::SpriteHead(0), Field::FirstSprite(a))
        } else {
            (Field::FirstSprite(a), Field::SpriteHead(0))
        };
        let mut source = self.get(from);
        let mut dest = self.get(to);
        for _ in 0..current.abs_diff(needed) {
            let next = self.get(Field::SpriteLink(source as u32));
            self.set(Field::SpriteLink(source as u32), dest);
            dest = source;
            source = next;
        }
        self.set(from, source);
        self.set(to, dest);
        self.set(
            Field::FreeSprites(0),
            free.wrapping_add(current).wrapping_sub(needed),
        );
        self.set(Field::SpriteCount(a), needed);
        true
    }
    fn queue_frame(&mut self, a: u32, frame: u16) -> Result {
        let base = Place::frame(frame);
        let size = self.rom.at(base)[0] as u16;
        let tail = self.get(Field::SpriteTail(0));
        // With nothing in the queue there is no limit for each frame, for a single oversized animation.
        let (end, first) = tail.overflowing_add(size * 4);
        if (!first && end >= 80) || !self.resize_tiles(a, size) {
            self.set(Field::Pending(a), frame);
            return Ok(());
        }
        let p = self.queue_tiles(a, frame, size);
        self.set(
            Field::AnimationFrame(a),
            self.rom.link(p) as u16 ^ if frame < 0x8000 { 0x8000 } else { 0 },
        );
        let order = self.rom.at(p + 3)[0] & 7;
        self.set(
            Field::DepthOrder(a),
            if order == 0 { 0 } else { 0x8000 | order as u16 },
        );
        if order != 0 {
            self.set(
                Field::DepthOffset(a),
                (self.rom.at(base + u32::MAX)[0] as i8 as u16) << 2,
            )
        }
        self.drawing_time(1430 + size as u64 * 910)
    }
    pub(crate) fn animate(&mut self, a: u32) -> Result {
        let pending = self.get(Field::Pending(a));
        if pending != 0 {
            self.set(Field::Pending(a), 0);
            if pending != 0xffff {
                return self.queue_frame(a, pending);
            }
        }
        let sum = self.get(Field::Period(a)) as u32 + self.get(Field::Phase(a)) as u32;
        self.set(Field::Phase(a), sum as u16 & 127);
        self.drawing_time(32)?;
        if sum < 128 {
            return Ok(());
        }
        let sequence = self.get(Field::Sequence(a));
        if sequence == 0 {
            return Ok(());
        }
        let left = self.get(Field::Left(a)).wrapping_sub(1);
        self.set(Field::Left(a), left);
        let table = sequence as u32;
        let cursor = if left == 0 {
            let repeat = self.get(Field::Repeat(a));
            if repeat == 0 {
                self.set(Field::Period(a), 0);
                let pose = self.get(Field::Pose(a));
                self.set(Field::Pose(a), pose | 0x8000);
                self.actor_event(a, 8);
                return Ok(());
            }
            if repeat >= 128 {
                self.set(Field::Repeat(a), 0)
            }
            self.set(Field::Left(a), repeat & 127);
            let direction = self.get(Field::Facing(a));
            self.pose_byte(table + direction as u32) as u16
        } else {
            self.get(Field::Cursor(a))
        };
        self.set(Field::Cursor(a), cursor.wrapping_add(2));
        let frame = self.pose_word(table + cursor as u32);
        self.queue_frame(a, frame)
    }
    /// Send the tiles of every actor's picture again, after portraits
    /// were in their place.
    pub(crate) fn reload_frames(&mut self) -> Result {
        let last = self.get(Field::LastActor(0));
        if last < 0x8000 {
            for i in (0..=last as u32).rev().step_by(2) {
                let a = self.get(Field::Active(i)) as u32;
                self.reload_frame(a)?
            }
        }
        self.submit_sprites();
        self.wait_sprites()
    }
    fn reload_frame(&mut self, a: u32) -> Result {
        if self.get(Field::Pending(a)) != 0 {
            loop {
                self.animate(a)?;
                if self.get(Field::Pending(a)) == 0 {
                    return Ok(());
                }
                self.submit_sprites();
                self.next_vblank()?
            }
        }
        let cursor = self.get(Field::Cursor(a)).wrapping_sub(2);
        let table = self.get(Field::Sequence(a)) as u32;
        let frame = self.pose_word(table + cursor as u32);
        let size = self.get(Field::SpriteCount(a));
        if size == 0 {
            return self.drawing_time(300);
        }
        let (end, first) = self.get(Field::SpriteTail(0)).overflowing_add(size * 4);
        if !first && end >= 80 {
            self.submit_sprites();
            self.wait_sprites()?
        }
        self.queue_tiles(a, frame, size);
        self.drawing_time(700 + size as u64 * 910)
    }
    /// Queue a picture's tiles for the next frame. Returns the place after them.
    fn queue_tiles(&mut self, a: u32, frame: u16, size: u16) -> Place {
        let base = Place::frame(frame);
        let mut tail = self.get(Field::SpriteTail(0));
        let mut slot = self.get(Field::FirstSprite(a));
        let mut p = base + 1;
        for _ in 0..size {
            for table in [Asset::SlotTilesUpper, Asset::SlotTilesLower] {
                tail = tail.wrapping_add(2);
                let packed = self.rom.u16(p);
                self.set(Field::SpriteSource(tail as u32), packed & 0xffc0);
                self.set(Field::SpriteBank(tail as u32), 0x8e + (packed & 63));
                self.set(
                    Field::SpriteDest(tail as u32),
                    self.rom.u16(table + slot as usize),
                );
                p += 2
            }
            slot = self.get(Field::SpriteLink(slot as u32))
        }
        self.set(Field::SpriteTail(0), tail);
        p
    }
}
