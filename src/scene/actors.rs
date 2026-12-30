//! Creating, removing and placing actors. An actor can refer to an object whose mutable state survives scene changes.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::scene::collision::{Bound, cell};
use crate::scripts::dispatch::Service;
use crate::state::{Field, POSITION, Ref, SPEED};

impl Game<'_> {
    fn reset_pose(&mut self, actor: u32) {
        for field in [
            Field::BoundLeft,
            Field::BoundRight,
            Field::BoundTop,
            Field::BoundBottom,
            Field::ActorHeight,
            Field::Walk,
            Field::Pending,
            Field::AnimationFrame,
            Field::Sequence,
        ] {
            self.set(field(actor), 0)
        }
        self.set(Field::Pose(actor), 0xffff);
        self.set(Field::Phase(actor), 128);
        self.set(Field::Left(actor), 1)
    }
    fn hide_actor(&mut self, actor: u32) {
        self.reset_pose(actor);
        let count = self.get(Field::SpriteCount(actor));
        if count == 0 {
            return;
        }
        let free = self.get(Field::FreeSprites(0));
        self.set(Field::FreeSprites(0), free.wrapping_add(count));
        let mut link = self.get(Field::FirstSprite(actor));
        let mut head = self.get(Field::SpriteHead(0));
        for _ in 0..count {
            let next = self.get(Field::SpriteLink(link as u32));
            self.set(Field::SpriteLink(link as u32), head);
            head = link;
            link = next;
        }
        self.set(Field::SpriteHead(0), head);
        self.set(Field::FirstSprite(actor), link);
        self.set(Field::SpriteCount(actor), 0)
    }
    pub(crate) fn spawn_actor(&mut self) -> Result {
        let Some(slot) = (0..88u32)
            .step_by(2)
            .rev()
            .find(|&a| self.get(Field::Kind(a)) >= 0x8000)
        else {
            return Ok(());
        };
        let kind = self.get(Field::Argument(0));
        self.set(Field::Kind(slot), kind);
        self.reset_pose(slot);
        for field in SPEED {
            self.set(field(slot), 0)
        }
        for field in [
            Field::DepthOrder,
            Field::Armor,
            Field::Conversation,
            Field::SpriteCount,
            Field::FirstSprite,
            Field::Facing,
            Field::Record,
            Field::Layer,
        ] {
            self.set(field(slot), 0)
        }
        self.set(Field::Item(slot), 0xffff);
        let mut depth = 0u16;
        for (i, p) in POSITION.into_iter().enumerate() {
            let v = self.get(Field::Argument(2 + i as u32 * 2)) << 2;
            self.set(p(slot), v);
            if i < 2 {
                depth = depth.wrapping_add(v)
            }
        }
        self.set(Field::Depth(slot), depth / 2);
        self.set(Field::Argument(0), slot as u16);
        self.set(Field::Argument(2), kind << 1);
        let flags = self
            .rom
            .u16(Asset::Kinds + 4 + kind.wrapping_mul(6) as usize);
        self.set(Field::Flags(slot), flags);
        let index = self.get(Field::LastActor(0)).wrapping_add(2);
        self.set(Field::LastActor(0), index);
        self.set(Field::Active(index as u32), slot as u16);
        let script = self.get(Field::Argument(8));
        if script < 0x8000 {
            let task = self.spawn_script(script, None)?;
            self.set(Field::ActorTask(slot), task);
        }
        self.spend(1450 + ((86 - slot) * 55) as u64)
    }
    fn despawn(&mut self, actor: u32) -> Result {
        let last = self.get(Field::LastActor(0));
        if last >= 88 {
            return Err(format!("invalid active actor tail {last:04X}"));
        }
        let Some(index) = (0..=last as u32)
            .step_by(2)
            .find(|&i| self.get(Field::Active(i)) == actor as u16)
        else {
            return Err(format!("actor {actor:04X} is not active"));
        };
        self.hide_actor(actor);
        self.set(Field::Kind(actor), 0xffff);
        for i in (index..last as u32).step_by(2) {
            let next = self.get(Field::Active(i + 2));
            self.set(Field::Active(i), next)
        }
        self.set(Field::LastActor(0), last.wrapping_sub(2));
        Ok(())
    }
    fn mark_position(&mut self, index: u16) -> [u16; 3] {
        let base = self.place(Ref::Marks) + 1 + 6 * index as u32;
        [0, 2, 4].map(|off| self.data16(base + off) << 2)
    }
    fn walk_target(&mut self, entry: Service, a: u32, arg: u16) {
        let (direct, x, y) = match entry {
            Service::WalkToMark | Service::WalkDirectToMark => {
                let [x, y, _] = self.mark_position(arg);
                (entry == Service::WalkDirectToMark, x, y)
            }
            Service::WalkToActor | Service::WalkDirectToActor => {
                (entry == Service::WalkDirectToActor, 0, arg)
            }
            Service::WalkToPlayer | Service::WalkDirectToPlayer => {
                let player = self.get(Field::Player(0));
                self.set(Field::Argument(2), player);
                (entry == Service::WalkDirectToPlayer, 0, player)
            }
            _ => (
                entry == Service::WalkDirectTo,
                arg << 2,
                self.get(Field::Argument(4)) << 2,
            ),
        };
        self.set(Field::Mode(a), direct as u16);
        self.set(Field::GoalX(a), x);
        self.set(Field::GoalY(a), y);
        self.set(Field::Walk(a), 1)
    }
    // Check the four occupied grid cells against dynamic bounds.
    fn hits_wall(&mut self, actor: u32, animation: u16) -> Result<bool> {
        let kind = self.get(Field::Kind(actor));
        let (pose, _) = self.pose_header(kind, animation);
        let data: [u8; 8] = std::array::from_fn(|i| self.pose_byte(pose as u32 + i as u32));
        let [x, y, z] = POSITION.map(|p| self.get(p(actor)) / 4);
        let edge = |v: u16, i: usize| v.wrapping_add_signed(data[i] as i8 as i16);
        let (xl, xh, yl, yh) = (edge(x, 3), edge(x, 4), edge(y, 5), edge(y, 6));
        let top = z.wrapping_add(data[7] as u16);
        for (addr, v) in [
            (Field::Local0(0), xl),
            (Field::Local1(0), xh),
            (Field::Local2(0), yl),
            (Field::Local3(0), yh),
            (Field::Local4(0), z),
            (Field::Local5(0), top),
            (Field::MovingActor(0), actor as u16),
        ] {
            self.set(addr, v)
        }
        for cy in [yh, yl] {
            for cx in [xl, xh] {
                let mut link = self.get(Field::ActorCell(cell(cx, cy)));
                let mut remaining = 0x430;
                while link < 0x8000 {
                    if remaining == 0 {
                        return Err("cyclic collision chain".into());
                    }
                    remaining -= 1;
                    let b = self.linked_box(link);
                    if xh >= b.get(self, Bound::Left)
                        && xl <= b.get(self, Bound::Right)
                        && yh >= b.get(self, Bound::Top)
                        && yl <= b.get(self, Bound::Bottom)
                        && top >= b.get(self, Bound::Floor)
                        && z < b.get(self, Bound::Ceiling)
                    {
                        let owner = b.owner(self);
                        if owner != actor as u16
                            && (owner != self.get(Field::Player(0))
                                || self.get(Field::Flags(actor)) & 3 != 3)
                        {
                            return Ok(true);
                        }
                    }
                    link = self.next_link(link)
                }
            }
        }
        Ok(false)
    }
    /// Returns false for user interface and sound services handled by the engine.
    pub(crate) fn actor_service(&mut self, entry: Service) -> Result<bool> {
        let a = self.get(Field::Argument(0)) as u32;
        let arg = self.get(Field::Argument(2));
        let result = match entry {
            Service::SetAnimation => {
                self.set_pose(a, arg)?;
                None
            }
            Service::SetFacing => {
                self.face(a, arg)?;
                None
            }
            Service::SetPose => {
                let dir = self.get(Field::Argument(4));
                self.set_pose(a, arg)?;
                self.face(a, dir)?;
                None
            }
            Service::Spawn => {
                self.spawn_actor()?;
                return Ok(true);
            }
            Service::Remove => {
                self.despawn(a)?;
                None
            }
            Service::Hide => {
                self.hide_actor(a);
                None
            }
            Service::DetachTask | Service::ClaimTask => {
                let task = if entry == Service::DetachTask {
                    0xffff
                } else {
                    self.get(Field::Current(0))
                };
                self.set(Field::ActorTask(a), task);
                None
            }
            Service::SetVelocity | Service::Halt | Service::SetPosition => {
                let fields = if entry == Service::SetPosition {
                    POSITION
                } else {
                    SPEED
                };
                for (i, p) in fields.into_iter().enumerate() {
                    let v = if entry == Service::Halt {
                        0
                    } else {
                        self.get(Field::Argument(2 + i as u32 * 2))
                    };
                    self.set(p(a), v)
                }
                None
            }
            Service::VelocityX => Some(self.get(Field::SpeedX(a))),
            Service::VelocityY => Some(self.get(Field::SpeedY(a))),
            Service::VelocityZ => Some(self.get(Field::SpeedZ(a))),
            Service::ActorX => Some(self.get(Field::X(a)) / 4),
            Service::ActorY => Some(self.get(Field::Y(a)) / 4),
            Service::ActorZ => Some(self.get(Field::Z(a)) / 4),
            Service::Raise => {
                let z = self.get(Field::Z(a));
                self.set(Field::Z(a), z.wrapping_add(arg << 2));
                None
            }
            Service::PlaceAtMark => {
                let target = self.mark_position(arg);
                for (p, v) in POSITION.into_iter().zip(target) {
                    self.set(p(a), v)
                }
                self.set(Field::Walk(a), 0);
                None
            }
            Service::DistanceToPlayer | Service::Distance => {
                let b = if entry == Service::DistanceToPlayer {
                    self.get(Field::Player(0))
                } else {
                    arg
                } as u32;
                let delta = [POSITION[0], POSITION[1]]
                    .map(|p| (self.get(p(a)).wrapping_sub(self.get(p(b))) as i16).unsigned_abs());
                Some(delta[0].max(delta[1]) / 4)
            }
            Service::HitsWall => Some(if self.hits_wall(a, arg)? { 0xffff } else { 0 }),
            Service::WalkToMark
            | Service::WalkDirectToMark
            | Service::WalkToActor
            | Service::WalkDirectToActor
            | Service::WalkToPlayer
            | Service::WalkDirectToPlayer
            | Service::WalkTo
            | Service::WalkDirectTo => {
                self.walk_target(entry, a, arg);
                None
            }
            Service::StopWalking => {
                self.set(Field::Walk(a), 0);
                None
            }
            Service::PlayerActor => Some(self.get(Field::Player(0))),
            Service::ActorObject => Some(self.get(Field::Item(a))),
            Service::GetFacing => Some(self.get(Field::Facing(a)) & 255),
            Service::SetLayer => {
                let value = self.get(Field::Layer(a)) & 0x7ffe;
                self.set(Field::Layer(a), value | arg);
                None
            }
            Service::GetLayer => Some(self.get(Field::Layer(a)) & 0x8001),
            Service::SetConversation => {
                self.set(Field::Conversation(a), arg);
                None
            }
            Service::GetActorFlags => Some(self.get(Field::Flags(a))),
            Service::GetStory => Some(self.get(Field::StoryBits(a))),
            Service::GetArmor => Some(self.get(Field::Armor(a))),
            Service::SetActorFlags
            | Service::AddActorFlags
            | Service::KeepActorFlags
            | Service::SetStory
            | Service::SetStoryBits
            | Service::KeepStoryBits
            | Service::SetArmor
            | Service::RaiseArmor
            | Service::LowerArmor => {
                let field = match entry {
                    Service::SetArmor | Service::RaiseArmor | Service::LowerArmor => {
                        Field::Armor(a)
                    }
                    Service::SetActorFlags | Service::AddActorFlags | Service::KeepActorFlags => {
                        Field::Flags(a)
                    }
                    _ => Field::StoryBits(a),
                };
                let old = self.get(field);
                let new = match entry {
                    Service::AddActorFlags | Service::SetStoryBits => old | arg,
                    Service::KeepActorFlags | Service::KeepStoryBits => old & arg,
                    Service::RaiseArmor => old.wrapping_add(arg),
                    Service::LowerArmor => old.wrapping_sub(arg),
                    _ => arg,
                };
                self.set(field, new);
                None
            }
            Service::TypeProperty
            | Service::ObjectTypeProperty
            | Service::ObjectFlags
            | Service::ObjectType => {
                let kind = if entry == Service::TypeProperty {
                    self.get(Field::Kind(a))
                } else {
                    self.rom.u16(Asset::Objects + 3 + a as usize)
                };
                Some(if entry == Service::ObjectType {
                    kind
                } else {
                    self.rom.u16(
                        Asset::Kinds
                            + 2
                            + kind.wrapping_mul(6) as usize
                            + if entry == Service::ObjectFlags { 2 } else { 0 },
                    )
                })
            }
            Service::GetRecordByte
            | Service::GetState
            | Service::GetHealth
            | Service::GetOwner
            | Service::SetRecordByte
            | Service::SetState
            | Service::AddState
            | Service::KeepState
            | Service::SetHealth
            | Service::GetObjectRecordByte
            | Service::GetObjectState
            | Service::ObjectCount
            | Service::ObjectOwner
            | Service::SetObjectRecordByte
            | Service::SetObjectState
            | Service::AddObjectState
            | Service::KeepObjectState
            | Service::SetObjectCount
            | Service::SetObjectOwner
            | Service::GiveToPlayer
            | Service::Discard
            | Service::ClearOwner
            | Service::IsOwned
            | Service::IsOwner
            | Service::UseUp
            | Service::AddObjectCount => self.record_service(entry, a, arg),
            _ => return self.combat_service(entry, a, arg),
        };
        if let Some(value) = result {
            self.set(Field::Argument(0), value)
        }
        self.spend(210)?;
        Ok(true)
    }
}
