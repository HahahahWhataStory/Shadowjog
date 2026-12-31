//! Setting up a scene: the party and objects in it, the camera, the first
//! picture of the map and the grid of boxes that can hide an actor.
pub(crate) mod actors;
pub(crate) mod animation;
pub(crate) mod collision;
pub(crate) mod drawing;
pub(crate) mod map;
pub(crate) mod movement;
pub(crate) mod sight;
pub(crate) mod sprites;
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::scene::collision::{BOUNDS, Bound, BoxId, END};
use crate::state::inventory::Record;
use crate::state::roster::{Member, Stat};
use crate::state::tables::MAP_SOURCE;
use crate::state::{Attribute, Field, Ref, SCROLL};

const NONE: u16 = 0xffff;
const HERO: u16 = 11;
/// Offset of the next free link between boxes and cells.
const LINKS: Field = Field::NextLink(0);

impl Game<'_> {
    /// Fill in what an actor takes from the object it stands for.
    fn identify(&mut self, a: u32, object: u16) {
        self.set(Field::Item(a), object);
        let p = Asset::Objects + object as u32;
        let kind = self.data16(p) & 0xc0;
        self.set(Field::Layer(a), (kind << 8).rotate_left(1));
        let record = Record::from_asset(self.data16(p + 1));
        self.set(Field::Record(a), record.0)
    }
    /// A new member joins with script, position, direction, object
    /// and wages from the arguments.
    pub(crate) fn join_party(&mut self) -> Result {
        let last = self.get(Field::PartyLast(0)).wrapping_add(2);
        self.set(Field::PartyLast(0), last);
        let i = last as u32;
        let [script, direction, object, wages] =
            [0, 8, 10, 12].map(|p| self.get(Field::Argument(p)));
        self.set(Field::MemberScript(i), script);
        let charisma = self.attribute(Attribute::Leadership) as u16;
        let wages = wages.wrapping_add((wages >> 3).wrapping_mul(charisma));
        self.set(Field::Wage(i), wages);
        self.set(Field::MemberObject(i), object);
        let behavior = self.data16(Asset::Objects + 5 + object as u32);
        self.set(Field::Argument(8), behavior);
        self.spawn_actor()?;
        let a = self.get(Field::Argument(0));
        self.set(Field::Temp4(0), direction);
        self.face(a as u32, direction)?;
        let first = self.get(Field::PartyLast(0)) == 0;
        if first {
            self.set(Field::Player(0), a)
        }
        self.identify(a as u32, object);
        if first {
            let flags = self.get(Field::Flags(a as u32));
            self.set(Field::Flags(a as u32), flags | 3)
        }
        self.set(Field::PartyActor(i), a);
        self.wear_armor(a as u32, object);
        self.drawing_time(5100)
    }
    fn wear_armor(&mut self, a: u32, object: u16) {
        let member = self.member(object);
        let armor = Member(member).get(self, Stat::Rating);
        self.set(Field::Armor(a), armor)
    }
    /// The party appears where the player enters.
    pub(crate) fn place_party(&mut self) -> Result {
        self.set(Field::Player(0), NONE);
        self.set(Field::SceneReady(0), NONE);
        let last = self.get(Field::PartyLast(0));
        if last >= 0x8000 {
            return Ok(());
        }
        for i in (0..last as u32 + 2).step_by(2).rev() {
            for (to, from) in [
                (2, Field::Local1(0)),
                (4, Field::Local2(0)),
                (6, Field::Local3(0)),
            ] {
                let v = self.get(from);
                self.set(Field::Argument(to), v)
            }
            let script = self.get(Field::MemberScript(i));
            let object = self.get(Field::MemberObject(i));
            self.set(Field::Argument(0), script);
            let behavior = self.data16(Asset::Objects + 5 + object as u32);
            self.set(Field::Argument(8), behavior);
            self.spawn_actor()?;
            let id = self.get(Field::Argument(0));
            let a = id as u32;
            if script == HERO {
                self.set(Field::Player(0), id)
            }
            let direction = self.get(Field::Local0(0));
            self.face(a, direction)?;
            self.identify(a, object);
            self.wear_armor(a, object);
            if script == HERO {
                let armor = self.get(Field::Armor(a));
                if self.attribute(Attribute::DermalArmor) != 0 {
                    self.set(Field::Armor(a), armor.wrapping_add(2))
                }
            } else {
                let flags = self.get(Field::Flags(a));
                self.set(Field::Flags(a), flags | 3)
            }
            self.set(Field::PartyActor(i), id);
            self.drawing_time(5400)?
        }
        Ok(())
    }
    /// Objects lie in the scene until someone takes them.
    pub(crate) fn place_objects(&mut self) -> Result {
        let base = self.place(Ref::Scene);
        let count = self.data8(base + 4);
        let mut p = 5;
        let edited = self
            .world
            .room
            .as_ref()
            .map(|r| r.layers[crate::assets::world::OBJECT].clone());
        if edited.is_some() {
            p += 6 * u32::from(count);
        }
        for i in 0..edited.as_ref().map_or(count as usize, Vec::len) {
            let (pos, object) = if let Some(entries) = &edited {
                let e = &entries[i];
                ([e.bounds[0], e.bounds[1], e.bounds[2]], e.value)
            } else {
                let [x, y, object] = [0, 2, 4].map(|i| self.data16(base + p + i));
                p += 6;
                ([x & 0x7ff, y & 0x7ff, x >> 11 | y >> 11 << 5], object)
            };
            for (k, v) in pos.into_iter().enumerate() {
                self.set(Field::Argument(2 + 2 * k as u32), v);
            }
            let data = Asset::Objects + object as u32;
            let always = self.data8(data) as u16;
            let record = Record::from_asset(self.data16(data + 1));
            self.drawing_time(900)?;
            if always | self.get(Field::StoryPhase(0)) == 0
                || record.present() && record.owner(self) != NONE
            {
                continue;
            }
            for (to, from) in [(0, 3), (8, 5)] {
                let v = self.data16(data + from);
                self.set(Field::Argument(to), v)
            }
            if edited.is_some() && self.get(Field::FreeTask(0)) >= 96 {
                return Err("No task slots for edited object".into());
            }
            self.spawn_actor()?;
            let a = self.get(Field::Argument(0)) as u32;
            self.identify(a, object);
            if let Some(entries) = &edited
                && entries[i].extra != 0
            {
                use crate::assets::world::Action;
                let entry = &entries[i];
                let action = entry
                    .door()
                    .map_or(Action::Talk(entry.talk()), Action::Door);
                self.world.actions.push((a, object, action));
            }
            self.drawing_time(2700)?
        }
        self.move_place(Ref::SceneBoxes, base + p);
        Ok(())
    }
    /// Keep a screen position within the part of the map that
    /// scripts have opened. Both axes run diagonally.
    pub(crate) fn within_limits(&mut self, at: [u16; 2]) -> [u16; 2] {
        if self.limits().is_none() {
            return at;
        }
        let limits = self.place(Ref::Limits);
        let [left, right, top, bottom] = [0, 2, 4, 6].map(|i| self.data16(limits + i));
        if left == NONE {
            return at;
        }
        let x = at[0].wrapping_sub(0x400);
        let y = 0x940u16.wrapping_sub(at[1]) << 1;
        let old = [y.wrapping_sub(x) >> 3, y.wrapping_add(x) >> 3];
        let clamp = |v: u16, low: u16, high: u16| {
            let v = v.max(low);
            v.min(high)
        };
        let [a, b] = [clamp(old[0], left, right), clamp(old[1], top, bottom)];
        if [a, b] == old && old[0] != right && old[1] != bottom {
            return at;
        }
        [
            (b.wrapping_sub(a) << 2).wrapping_add(0x400),
            0x940u16.wrapping_sub(b.wrapping_add(a) << 1),
        ]
    }
    /// Point the camera at the entrance.
    pub(crate) fn place_camera(&mut self) -> Result {
        let [x, y, z] = [Field::Local1(0), Field::Local2(0), Field::Local3(0)].map(|p| self.get(p));
        let (v, borrow) = 0x488u16.overflowing_sub(x);
        let v = v.wrapping_sub(y).wrapping_sub(borrow as u16);
        let at = [y.wrapping_add(0x100).wrapping_sub(x) << 2, v >> 1 << 2];
        for i in 0..2 {
            self.set(SCROLL[i], at[i])
        }
        let [sx, sy] = self.within_limits(at);
        self.set(Field::Local3(0), z << 2);
        let sy = sy.wrapping_add(0x100).wrapping_sub(z << 2);
        for (p, v, limit) in [(SCROLL[0], sx, 0x800), (SCROLL[1], sy, 0x47c)] {
            self.set(p, if v < 0x8000 { v.min(limit) } else { 0 })
        }
        self.drawing_time(2000)
    }
    /// Scroll one screen's width with the picture off, so that every
    /// column is drawn once.
    pub(crate) fn draw_map(&mut self, level: Option<Vec<u16>>) -> Result {
        self.blank()?;
        let busy = self.get(Field::MapBusy(0));
        self.set(Field::MapBusy(0), busy.wrapping_sub(1));
        let limits = self.limits();
        self.set_limits(None);
        self.set(Field::ScrollSpeedY(0), 0);
        let x = self.get(SCROLL[0]);
        let (start, step) = if x >= 0x400 {
            (x - 0x400, 32)
        } else {
            (x + 0x400, 0xffe0)
        };
        self.set(SCROLL[0], start);
        self.set(Field::ScrollSpeedX(0), step);
        for _ in 0..32 {
            self.scroll_map()?;
            self.map_strips();
            self.drawing_time(2600)?
        }
        self.set(Field::ScrollSpeedX(0), 0);
        self.set_limits(limits);
        self.set(Field::MapBusy(0), busy);
        self.keep_map(level)
    }

    /// Enter a box into the list of every cell it covers.
    pub(crate) fn link_box(&mut self, b: BoxId) {
        let cell = |v: u16| (v & 0x3c0) >> 5;
        let [left, top, _, right, bottom] = [
            Bound::Left,
            Bound::Top,
            Bound::Floor,
            Bound::Right,
            Bound::Bottom,
        ]
        .map(|bound| b.get(self, bound));
        // One cell is always entered, even if the box wraps around.
        for row in (cell(top)..=cell(bottom).max(cell(top))).step_by(2) {
            for column in (cell(left)..=cell(right).max(cell(left))).step_by(2) {
                let cell = Field::SceneryCell((row * 16 + column) as u32);
                let link = self.get(LINKS);
                self.set(Field::LinkBox(link as u32), b.0);
                let next = self.get(cell);
                self.set(Field::LinkNext(link as u32), next);
                self.set(cell, link);
                self.set(LINKS, link + 2);
                self.devices.elapse(470)
            }
            self.devices.elapse(170)
        }
    }
    fn signed(&mut self, p: Place) -> u16 {
        self.data8(p) as i8 as u16
    }
    /// Boxes of the shapes that make up one layer of the map.
    fn shape_boxes(&mut self, b: &mut BoxId) -> Result {
        let list = MAP_SOURCE.at(self.get(Field::Shapes(0)) as u32);
        self.devices.elapse(8);
        let count = list.get(self, 0);
        let mut p = 1;
        for _ in 0..count {
            let shape = list.word(self, p);
            let height = list.get(self, p + 2) as u16;
            let [x, y] = [3, 4].map(|i| list.get(self, p + i) as u16 * 4);
            p += 5;
            self.drawing_time(430)?;
            if shape & 0x6000 != 0 || height >= 0x80 {
                continue;
            }
            let z = height * 8;
            let mirrored = shape >= 0x8000;
            let data = self.data16(Asset::Shapes + (shape << 1) as u32);
            let data = Asset::ShapeData + data as u32;
            let boxes = self.data8(data + 7);
            let mut q = data + 8 + 5 * self.data8(data) as u32;
            for _ in 0..boxes {
                let [x, y] = if mirrored { [y, x] } else { [x, y] };
                for (i, origin) in [x, y, z].into_iter().enumerate() {
                    let low = self.signed(q).wrapping_add(origin);
                    let high = low.wrapping_add(self.data8(q + 1) as u16);
                    q += 2;
                    let axis = if mirrored && i < 2 { 1 - i } else { i };
                    b.set(self, BOUNDS[axis], low);
                    b.set(self, BOUNDS[axis + 3], high)
                }
                b.set_owner(self, 0);
                self.link_box(*b);
                *b = b.next();
                self.drawing_time(2600)?
            }
        }
        self.set(Field::Shapes(0), list.at(p).index(0) as u16);
        Ok(())
    }
    /// Boxes written out in the scene.
    fn scene_boxes(&mut self, p: &mut Place, b: &mut BoxId, owner: u16) -> Result {
        self.set(Field::Temp0(0), owner);
        let count = self.data8(*p);
        *p += 1;
        for _ in 0..count {
            for (i, bound) in BOUNDS.into_iter().enumerate() {
                let v = self.data16(*p + 2 * i as u32);
                b.set(self, bound, v)
            }
            *p += if owner == 0 { 12 } else { 14 };
            b.set_owner(self, owner);
            self.link_box(*b);
            *b = b.next();
            self.drawing_time(1500)?
        }
        Ok(())
    }
    fn clear_boxes(&mut self) -> Result {
        self.set(LINKS, 0);
        for p in (0..0x200).step_by(2) {
            self.set(Field::SceneryCell(p), END)
        }
        self.drawing_time(24_000)
    }
    /// Boxes of the scenery on the map just loaded, without those that only
    /// keep the player inside of a scene. Leaves the lists of the scene unset.
    pub(crate) fn map_boxes(&mut self) -> Result<Vec<[u16; 6]>> {
        let shapes = self.get(Field::Shapes(0));
        self.clear_boxes()?;
        let mut end = BoxId(0);
        for _ in 0..2 {
            self.shape_boxes(&mut end)?
        }
        self.set(Field::Shapes(0), shapes);
        let mut boxes = vec![];
        let mut b = BoxId(0);
        while b != end {
            boxes.push(BOUNDS.map(|bound| b.get(self, bound)));
            b = b.next()
        }
        Ok(boxes)
    }
    pub(crate) fn build_boxes(&mut self) -> Result {
        self.clear_boxes()?;
        let mut b = BoxId(0);
        for _ in 0..2 {
            self.shape_boxes(&mut b)?
        }
        let mut p = self.place(Ref::SceneBoxes);
        self.scene_boxes(&mut p, &mut b, 0)?;
        self.move_place(Ref::Triggers, p);
        for _ in 0..2 {
            self.scene_boxes(&mut p, &mut b, NONE)?
        }
        self.set(Field::SceneryEnd(0), b.0);
        let links = self.get(LINKS);
        self.set(Field::SceneryLinks(0), links);
        Ok(())
    }
    /// Nobody has walked anywhere yet, so followers stand still.
    pub(crate) fn clear_trail(&mut self) -> Result {
        self.set(Field::TrailHead(0), 0);
        self.set(Field::TrailX(0), 0);
        self.set(Field::TrailY(0), 0);
        for p in (0..0x80).step_by(2) {
            self.set(Field::TrailZ(p), 0)
        }
        self.drawing_time(1700)
    }
}
