//! Per-frame scene simulation. Positions are quarter pixels. The collision
//! grid has 16 x 16 cells, each covering 64 x 64 pixels.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::scene::collision::{BOUNDS, END, FIRST_ACTOR_BOX, cell};
use crate::state::{Field, POSITION, Ref, SPEED};

impl Game<'_> {
    fn bounds(&mut self, a: u32) -> [u16; 6] {
        let [x, y, z] = POSITION.map(|p| self.get(p(a)) / 4);
        [
            x.wrapping_add(self.get(Field::BoundLeft(a))),
            y.wrapping_add(self.get(Field::BoundTop(a))),
            z,
            x.wrapping_add(self.get(Field::BoundRight(a))),
            y.wrapping_add(self.get(Field::BoundBottom(a))),
            z.wrapping_add(self.get(Field::ActorHeight(a))),
        ]
    }
    // Static geometry occupies the first links. Dynamic lists are rebuilt
    // in reverse actor order from the original positions before movement.
    fn collision_grid(&mut self, actors: &[u32]) -> Result {
        for offset in (0..512).step_by(2) {
            self.set(Field::ActorCell(offset), END)
        }
        self.drawing_time(5130)?;
        let mut link = self.get(Field::SceneryLinks(0));
        let mut id = FIRST_ACTOR_BOX;
        for &a in actors {
            if self.get(Field::Flags(a)) & 0x100 == 0 || self.get(Field::ActorHeight(a)) == 0 {
                continue;
            }
            let bounds = self.bounds(a);
            for (bound, v) in BOUNDS.into_iter().zip(bounds) {
                id.set(self, bound, v)
            }
            let [l, t, _, r, b, _] = bounds;
            let cells = [cell(l, t), cell(r, b), cell(r, t), cell(l, b)];
            for (i, &c) in cells.iter().enumerate() {
                if cells[..i].contains(&c) {
                    continue;
                }
                let head = self.get(Field::ActorCell(c));
                self.set(Field::LinkBox(link as u32), id.0);
                self.set(Field::LinkNext(link as u32), head);
                self.set(Field::ActorCell(c), link);
                link += 2
            }
            id.set_owner(self, a as u16);
            id = id.next();
            self.drawing_time(1970)?
        }
        self.set(Field::NextLink(0), link);
        Ok(())
    }
    // A zero-height contact is passable. The tallest
    // intersecting obstruction decides whether an actor can step up.
    fn obstruction(&mut self, a: u32, axis: usize, negative: bool) -> Result<u16> {
        let [l, t, z, r, b, h] = self.bounds(a);
        let cells = [cell(l, b), cell(l, t), cell(r, t), cell(r, b)];
        let order: &[usize] = match (axis, negative) {
            (0, false) => &[3, 2],
            (0, true) => &[0, 1],
            (1, false) => &[3, 0],
            (1, true) => &[2, 1],
            _ => &[0, 1, 2, 3],
        };
        let mut step = 0;
        let player = self.get(Field::Player(0));
        let special = self.get(Field::Flags(a)) & 3 == 3;
        let mut visited = 0;
        for &i in order {
            for actors in [false, true] {
                let grid = if actors {
                    Field::ActorCell
                } else {
                    Field::SceneryCell
                };
                let mut link = self.get(grid(cells[i]));
                while link < 0x8000 {
                    visited += 1;
                    if visited > 8192 {
                        return Err("cyclic collision grid".into());
                    }
                    let id = self.linked_box(link);
                    link = self.next_link(link);
                    let [left, top, floor, right, bottom, ceil] = BOUNDS.map(|b| id.get(self, b));
                    if r < left
                        || l > right
                        || b < top
                        || t > bottom
                        || h < floor
                        || z > ceil
                        || ceil - z < step
                    {
                        continue;
                    }
                    let owner = id.owner(self);
                    if !actors {
                        self.set(Field::Temp3(0), id.0)
                    }
                    if actors {
                        if owner == a as u16 || owner == player && special {
                            continue;
                        }
                        step = ceil - z
                    } else if owner == 0 {
                        step = ceil - z
                    } else if special
                        && (left..right).contains(&(self.get(Field::X(a)) / 4))
                        && (top..bottom).contains(&(self.get(Field::Y(a)) / 4))
                        && z >= floor
                    {
                        step = 64
                    }
                }
            }
            if axis == 2 && step != 0 {
                break;
            }
        }
        self.drawing_time(2990 + visited * 75)?;
        Ok(step)
    }
    fn arrive(&mut self, a: u32) {
        self.set(Field::SpeedX(a), 0);
        self.set(Field::SpeedY(a), 0);
        self.actor_event(a, 4)
    }
    pub(crate) fn actor_event(&mut self, a: u32, event: u16) {
        let mut task = self.get(Field::ActorTask(a));
        while task < 96 {
            if self.get(Field::Status(task as u32)) < 0x8000 {
                let events = self.get(Field::Events(task as u32));
                self.set(Field::Events(task as u32), events | event);
                break;
            }
            task = self.get(Field::Prev(task as u32))
        }
    }
    fn walk(&mut self, a: u32, timer: u16) -> Result {
        self.set(Field::Walk(a), timer - 1);
        if timer > 1 {
            return Ok(());
        }
        let mut tx = self.get(Field::GoalX(a));
        let mut ty = self.get(Field::GoalY(a));
        if tx == 0 {
            tx = self.get(Field::X(ty as u32));
            ty = self.get(Field::Y(ty as u32))
        }
        let dx = tx.wrapping_sub(self.get(Field::X(a))) as i16;
        let dy = ty.wrapping_sub(self.get(Field::Y(a))) as i16;
        let (x, y) = (dx.unsigned_abs(), dy.unsigned_abs());
        if x.wrapping_add(y) < 16 {
            self.arrive(a);
            return Ok(());
        }
        let mode = self.get(Field::Mode(a));
        let horizontal = if dx < 0 { 6 } else { 2 };
        let vertical = if dy < 0 { 4 } else { 0 };
        // Bit zero selects the axis-at-a-time path. Mode zero starts
        // eight-way walking and caches the chosen direction in bits 2..4.
        let direct = mode & 1 == 0;
        let direction = if direct {
            if y / 2 >= x {
                vertical
            } else if x / 2 >= y {
                horizontal
            } else {
                match (dx < 0, dy < 0) {
                    (false, false) => 1,
                    (false, true) => 3,
                    (true, true) => 5,
                    (true, false) => 7,
                }
            }
        } else {
            let blocked = self.get(Field::Flags(a)) & 8 != 0;
            let prefer_y = mode & 2 != 0;
            let swap = blocked || if prefer_y { y < 12 } else { x < 12 };
            if swap && !blocked {
                self.set(Field::Mode(a), mode ^ 2)
            }
            if swap ^ prefer_y {
                vertical
            } else {
                horizontal
            }
        };
        self.set(Field::Argument(0), a as u16);
        self.set(Field::Argument(2), direction);
        let face = !direct || mode == 0 || mode >> 2 == direction;
        if direct && (mode == 0 || !face) {
            self.set(Field::Mode(a), (direction << 2) | 2)
        }
        if face {
            self.face(a, direction)?
        }
        let table = if self.get(Field::Pose(a)) == 2 {
            Asset::RunPoses
        } else {
            Asset::WalkPoses
        };
        let index = table + 2 * direction as usize;
        self.set(Field::SpeedX(a), self.rom.u16(index));
        self.set(Field::SpeedY(a), self.rom.u16(index + 16));
        let delay = if !direct && self.get(Field::Flags(a)) & 8 != 0 {
            30
        } else {
            2
        };
        self.set(Field::Walk(a), delay);
        Ok(())
    }
    fn integrate(&mut self, a: u32) -> Result {
        let timer = self.get(Field::Walk(a));
        if timer != 0 {
            self.walk(a, timer)?
        }
        let mut flags = self.get(Field::Flags(a)) & !8;
        self.set(Field::Flags(a), flags);
        if self.debug.ghost && a == self.get(Field::Player(0)) as u32 {
            // Through everything, at the same height.
            flags &= !(64 | 32);
            self.set(Field::SpeedZ(a), 0)
        }
        for (axis, field) in POSITION[..2].iter().enumerate() {
            let speed = self.get(SPEED[axis](a));
            if speed == 0 {
                continue;
            }
            let old = self.get(field(a));
            let (new, carry) = old.overflowing_add(speed);
            self.set(field(a), new);
            if flags & 64 == 0 {
                continue;
            }
            let step = self.obstruction(a, axis, carry)?;
            if step >= 5 {
                self.set(field(a), old);
                flags |= 8;
                self.set(Field::Flags(a), flags)
            } else if step != 0 {
                let z = self.get(Field::Z(a));
                self.set(Field::Z(a), z.wrapping_add(step * 4));
                self.set(Field::SpeedZ(a), 0)
            }
        }
        let mut dz = self.get(Field::SpeedZ(a));
        if flags & 32 != 0 {
            dz = dz.wrapping_sub(1);
            self.set(Field::SpeedZ(a), dz)
        }
        let z = self.get(Field::Z(a));
        let new = z.wrapping_add(dz);
        if new < 256 {
            self.set(Field::SpeedZ(a), 0)
        } else if new != z {
            self.set(Field::Z(a), new);
            if flags & 64 != 0 && self.obstruction(a, 2, false)? != 0 {
                self.set(Field::Z(a), z);
                self.set(Field::SpeedZ(a), 0)
            }
        }
        let depth = self.get(Field::X(a)).wrapping_add(self.get(Field::Y(a))) / 2;
        self.set(Field::Depth(a), depth);
        self.drawing_time(1720)
    }
    pub(crate) fn update_actors(&mut self) -> Result {
        let last = self.get(Field::LastActor(0));
        let mut actors = Vec::with_capacity(44);
        if last < 0x8000 {
            if last >= 88 {
                return Err(format!("invalid scene actor count {last}"));
            }
            for i in (0..=last).step_by(2).rev() {
                actors.push(self.get(Field::Active(i as u32)) as u32)
            }
        }
        self.collision_grid(&actors)?;
        for &a in &actors {
            if self.get(Field::Flags(a)) & 0x400 == 0 {
                self.integrate(a)?
            }
        }
        self.set(Field::AnimationBank(0), 0x8c);
        for a in actors {
            if self.get(Field::Flags(a)) & 0x400 != 0 {
                continue;
            }
            self.animate(a)?
        }
        Ok(())
    }
    pub(crate) fn triggers(&mut self) -> Result<bool> {
        let actor = self.get(Field::Player(0)) as u32;
        if actor >= 0x8000 {
            self.drawing_time(298)?;
            return Ok(false);
        }
        let pos = POSITION.map(|p| self.get(p(actor)) / 4);
        if self.world.room.is_some() {
            return self.world_triggers(pos);
        }
        let mut ptr = self.place(Ref::Triggers);
        for transitions in [false, true] {
            let n = self.data8(ptr);
            ptr += 1;
            for _ in 0..n {
                let inside = pos.iter().enumerate().all(|(i, &v)| {
                    let p = ptr + 2 * i as u32;
                    v >= self.data16(p) && v <= self.data16(p + 6)
                });
                if inside {
                    let id = self.data16(ptr + 12);
                    if transitions {
                        self.load_scene(id)?;
                        return Ok(true);
                    }
                    self.spawn_script(id, None)?;
                }
                ptr += 14;
            }
        }
        self.drawing_time(660)?;
        Ok(false)
    }
}
