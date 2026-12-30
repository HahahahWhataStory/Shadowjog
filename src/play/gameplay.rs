//! Per-frame input, cursor actions, room transitions, camera and party trail.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::scripts::dispatch::Service;
use crate::state::tables::{BACK, MAP_COLUMNS, MAP_ROWS, SCREEN};
use crate::state::{Byte, Field, POSITION, SCROLL};

impl Game<'_> {
    pub(crate) fn move_cursor(&mut self) -> Result {
        if self.get(Field::PointerShape(0)) == 0 {
            return self.drawing_time(158);
        }
        let mouse = &self.host.mouse;
        let walks = mouse.free && mouse.walks;
        let stick = mouse.stick;
        let pad = if walks {
            0
        } else {
            (self.get(Field::Held(0)) >> 8) & 15
        };
        let still = pad == 0 && stick == [0, 0];
        if still && let Some((x, y)) = self.host.mouse.target() {
            self.set_pointer_x(x);
            self.set(Field::PointerPosition(2), y);
        }
        for (axis, dir) in [pad, pad >> 2].into_iter().enumerate() {
            let velocity = Field::PointerVelocity(2 * axis as u32);
            let v = self.get(velocity) as i16;
            let v = if dir & 1 != 0 {
                v.max(0).saturating_add(48).min(768)
            } else if dir & 2 != 0 {
                v.min(0).saturating_sub(48).max(-768)
            } else {
                0
            };
            self.set(velocity, v as u16);
            let step = i32::from(v) + i32::from(stick[axis]);
            if axis == 0 {
                let [start, end] = self.host.mouse.reach();
                let x = self.pointer_x() + step;
                self.set_pointer_x(x.clamp(start << 8, end << 8))
            } else {
                let position = Field::PointerPosition(2);
                let y = i32::from(self.get(position)) + step;
                self.set(position, y.clamp(0x300, 0xce00) as u16)
            }
        }
        if still {
            self.point()?
        } else if self.get(Field::Focus(0)) < 0x8000 {
            self.release()?
        }
        self.drawing_time(560)
    }
    fn focus_task(&mut self, a: u32) -> Option<u32> {
        let mut t = self.get(Field::ActorTask(a));
        for _ in 0..48 {
            if t >= 96 {
                return None;
            }
            if self.get(Field::Status(t as u32)) < 0x8000 {
                return Some(t as u32);
            }
            t = self.get(Field::Prev(t as u32))
        }
        None
    }
    pub(crate) fn interact(&mut self) -> Result {
        self.drawing_time(146)?;
        if self.get(Field::AimingWeapon(0)) | self.get(Field::AimingSpell(0)) != 0
            || self.get(Field::Focus(0)) >= 0x8000
        {
            return Ok(());
        }
        let buttons = self.get(Field::Pressed(0)) & 0x8030;
        if buttons == 0 {
            return Ok(());
        }
        self.set(Field::Remote(0), 0);
        let actor = self.get(Field::PointerTarget(0)) as u32;
        let task = self.focus_task(actor);
        if task.is_none() && !self.host.settings.quick_items {
            return Ok(());
        }
        let mask = task.map_or(0, |t| self.get(Field::Status(t)));
        let player = self.get(Field::Player(0)) as u32;
        let [dx, dy, dz] = POSITION
            .map(|p| (self.get(p(player)).wrapping_sub(self.get(p(actor))) as i16).unsigned_abs());
        let near = dx.wrapping_add(dy) <= 160 && dz <= 128;
        if !near {
            if task.is_none() {
                return Ok(());
            }
            if buttons != 0x8000 || mask & 0x6002 == 0 {
                for (i, v) in [2, 2, 12, 3, 0, 0, 60].into_iter().enumerate() {
                    self.set(Field::Argument(2 * i as u32), v)
                }
                self.message()?;
                self.hide_cursor()?;
                return self.controller_edges();
            }
            self.set(Field::Remote(0), mask & 0x6682)
        }
        let actions = mask & 0x67f2;
        let items = if near && buttons & 0x8000 != 0 {
            self.quick_items(actor as u16)?
        } else {
            vec![]
        };
        if actions == 0 && items.is_empty() {
            return Ok(());
        }
        if self.host.mouse.roams {
            self.face_cursor(player)?;
        }
        if buttons & 0x8000 != 0 && !self.world.actions.is_empty() && near {
            let item = self.get(Field::Item(actor));
            if let Some(&(_, _, action)) = self
                .world
                .actions
                .iter()
                .find(|&&(a, o, _)| a == actor && o == item)
            {
                match action {
                    crate::assets::world::Action::Talk(node) => return self.world_dialogue(node),
                    crate::assets::world::Action::Door(id) => {
                        self.set(Field::Scene(0), id);
                        self.set(Field::SceneRequest(0), 0x7fff);
                        return Ok(());
                    }
                }
            }
        }
        let event = if buttons & 0x8000 != 0 {
            let news = self.host.settings.new_topics && actions & 2 != 0 && {
                let talk = self.get(Field::Conversation(actor));
                talk != 0 && self.person_is_new(talk)
            };
            let (chosen, item) = self.choose_action(actions, &items, news)?;
            if let Some(item) = item {
                self.hide_cursor()?;
                self.controller_edges()?;
                return self.use_quick_item(item, actor as u16);
            }
            if chosen & 2 == 0 {
                chosen
            } else {
                let talk = self.get(Field::Conversation(actor));
                if talk == 0 {
                    2
                } else {
                    self.set(Field::Argument(0), actor as u16);
                    self.set(Field::Argument(2), talk);
                    self.conversation_call(Service::Converse)?;
                    0
                }
            }
        } else if buttons & 32 != 0 {
            actions & 128
        } else if actions & 0x610 == 0x600 {
            0
        } else {
            actions & 0x610
        };
        if let Some(t) = self.focus_task(actor) {
            let queued = self.get(Field::Events(t));
            self.set(Field::Events(t), queued | event);
            self.hide_cursor()?;
            self.controller_edges()?
        }
        Ok(())
    }
    pub(crate) fn change_scene(&mut self) -> Result<bool> {
        let request = self.get(Field::SceneRequest(0));
        if request == 0xffff {
            return Ok(false);
        }
        if request != 0x7fff {
            self.blank()?;
            if request == 0xfffe {
                self.matrix()?;
                let record = self.get(Field::MatrixRecord(0));
                let hp = self.byte(Byte::DeckerHealth);
                crate::state::inventory::Record(record).set_quantity(self, hp)
            } else {
                let stop = self.get(Field::SceneStop(0));
                self.film(request, stop)?
            }
            self.init_engine()?
        }
        self.set(Field::SceneRequest(0), 0xffff);
        let scene = self.get(Field::Scene(0));
        self.load_scene(scene)?;
        Ok(true)
    }
    pub(crate) fn follow_player(&mut self) -> Result {
        let player = self.get(Field::Player(0)) as u32;
        let index = self.get(Field::TrailHead(0)) as u32;
        let fields = [
            (
                Field::X as fn(u32) -> Field,
                Field::TrailX as fn(u32) -> Field,
            ),
            (Field::Y, Field::TrailY),
            (Field::Z, Field::TrailZ),
            (Field::Facing, Field::TrailFacing),
        ];
        if self.get(Field::HitTicks(0)) != 0
            || fields[..3]
                .iter()
                .all(|&(p, q)| self.get(p(player)) == self.get(q(index)))
        {
            self.set(Field::TrailStopped(0), 0xffff)
        } else {
            let next = index.wrapping_sub(2) & 126;
            self.set(Field::TrailHead(0), next as u16);
            for (p, q) in fields {
                let v = self.get(p(player));
                self.set(q(next), v)
            }
            self.set(Field::TrailStopped(0), 0)
        }
        if player >= 0x8000 {
            return self.drawing_time(522);
        }
        let y = 0x910u16.wrapping_sub(self.get(Field::Depth(player)));
        let x = 0x400u16
            .wrapping_add(self.get(Field::Y(player)))
            .wrapping_sub(self.get(Field::X(player)));
        let [x, y] = self.within_limits([x, y]);
        let y = y.wrapping_add(256).wrapping_sub(self.get(Field::Z(player)));
        for (target, scroll, rate) in [
            (x, SCROLL[0], Field::ScrollSpeedX(0)),
            (y, SCROLL[1], Field::ScrollSpeedY(0)),
        ] {
            let distance = (target.wrapping_sub(self.get(scroll)) & 0xfff8) as i16;
            let speed = (distance >> 2).clamp(-32, 32) & !3;
            self.set(rate, speed as u16)
        }
        self.drawing_time(1040)
    }
    pub(crate) fn messages(&mut self) -> Result {
        for offset in [6, 4, 2, 0] {
            let win = self.get(Field::MessageWindow(offset));
            if win >= 0x8000 {
                continue;
            }
            let time = self.get(Field::MessageTime(offset)).wrapping_sub(1);
            self.set(Field::MessageTime(offset), time);
            if time == 0 {
                self.close_window(win)?;
                self.set(Field::MessageWindow(offset), 0xffff)
            }
        }
        let time = self.get(Field::ShakeTime(0));
        if time > 0 {
            self.set(Field::ShakeTime(0), time - 1);
            self.random_word()?;
            if self.get(Field::Argument(0)) < 0x3333 {
                let sound = 2 * self.roll(3)? as usize;
                let sound = self.rom.u16(Asset::MessageSounds + sound);
                self.sound_effect(sound, 32, 0xffff, 3)?
            }
        }
        self.drawing_time(522)
    }
}

impl Game<'_> {
    // Each 32x32 tilemap is a circular viewport into two
    // column-major map layers. Queue only strips crossed by the camera.
    pub(crate) fn scroll_map(&mut self) -> Result {
        let mut tile = [0u16; 2];
        let mut crossed = [false; 2];
        let mut forward = [false; 2];
        for (axis, limit) in [0x800, 0x47c].into_iter().enumerate() {
            let rate = [Field::ScrollSpeedX(0), Field::ScrollSpeedY(0)][axis];
            let old = self.get(SCROLL[axis]);
            let step = self.get(rate) as i16;
            let candidate = old.wrapping_add_signed(step) as i16;
            let new = candidate.clamp(0, limit) as u16;
            if candidate < 0 || candidate >= limit {
                self.set(rate, 0)
            }
            self.set(SCROLL[axis], new);
            forward[axis] = self.get(rate) < 0x8000;
            tile[axis] = new / 32 + u16::from(!forward[axis]);
            crossed[axis] = old / 32 != new / 32;
        }
        let [x, y] = tile;
        let [east, south] = forward;
        for (axis, changed) in crossed.into_iter().enumerate() {
            if !changed {
                continue;
            }
            let (strip, flag, base, first, stride, dest, buffer) = if axis == 0 {
                (
                    Field::ColumnDest as fn(u32) -> Field,
                    Field::ColumnsDirty(0),
                    x & 31,
                    y + south as u16,
                    2,
                    128 * (x + 32 * east as u16),
                    MAP_COLUMNS,
                )
            } else {
                (
                    Field::RowDest as fn(u32) -> Field,
                    Field::RowsDirty(0),
                    (y & 31) * 32,
                    x + east as u16,
                    128,
                    2 * (y + 32 * south as u16),
                    MAP_ROWS,
                )
            };
            self.set(strip(0), 0x7000 + base);
            self.set(strip(2), 0x7400 + base);
            for i in 0..32 {
                let src = (dest + stride * (first + i)) as u32;
                let dst = 2 * ((first + i) & 31) as u32;
                for layer in 0..2 {
                    let v = BACK.word(self, src + 0x3000 * layer);
                    buffer.set_word(self, dst + 64 * layer, v);
                }
            }
            let dirty = self.get(flag);
            self.set(flag, dirty.wrapping_add(1));
            self.drawing_time(if axis == 0 { 6030 } else { 7540 })?
        }
        self.drawing_time(1108)
    }
}

impl Game<'_> {
    pub(crate) fn clear_map(&mut self) -> Result {
        for offset in (0..0x6000).step_by(2).rev() {
            BACK.set_word(self, offset, 0);
            if offset & 127 == 0 {
                self.drawing_time(64 * 78)?
            }
        }
        Ok(())
    }
    /// Move the tiles of the backdrop to where they were sent. A carry goes on to
    /// the next tile, as in the original.
    pub(crate) fn rebase_tiles(&mut self) -> Result {
        let mut carry = false;
        for i in (0..0x3a0u32).rev() {
            let v = SCREEN.word(self, 2 * i);
            let (tile, next) = v.overflowing_add(0x2017 + u16::from(carry));
            SCREEN.set_word(self, 2 * i, tile);
            carry = next;
            if i & 31 == 0 {
                self.drawing_time(32 * 121)?
            }
        }
        self.devices.fast_work = true;
        Ok(())
    }
}
