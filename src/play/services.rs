//! Small game services: story, money, party, equipment, aiming and the groups
//! of actors that move together. Oddities
//! are the original's own.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::devices::settings::Setting::*;
use crate::scripts::dispatch::Service;
use crate::state::roster::{Member, PLAYER, Sheet, Stat};
use crate::state::{Field, POSITION, Ref, SPEED, WORK};

const NONE: u16 = 0xffff;

// Shared variables of the helicopter, serpent, swarm and orbiting spirits.
const CENTER: [Field; 3] = [
    Field::GroupCenter(0),
    Field::GroupCenter(2),
    Field::GroupCenter(4),
];
const GOAL: [Field; 3] = [
    Field::GroupGoal(0),
    Field::GroupGoal(2),
    Field::GroupGoal(4),
];
const POINT: [Field; 3] = [Field::GroupEnd(0), Field::GroupEnd(2), Field::GroupEnd(4)];
const CIRCLE: u16 = 0x1ff;

fn flag(v: bool) -> u16 {
    if v { NONE } else { 0 }
}

impl Game<'_> {
    pub(crate) fn small_service(&mut self, entry: Service, a: u32, arg: u16) -> Result<bool> {
        let value = a as u16;
        let result = match entry {
            // Scenes and story.
            Service::TravelToScene => {
                let scene = self.get(Field::Argument(4));
                self.set(Field::SceneRequest(0), value);
                self.set(Field::SceneStop(0), arg);
                self.set(Field::Scene(0), scene);
                None
            }
            Service::GoToScene => {
                self.set(Field::Scene(0), value);
                self.set(Field::SceneRequest(0), 0x7fff);
                None
            }
            Service::AdvanceStoryPhase => {
                // A bit rotated through carry, 17 positions in all.
                let bit = 1u32 << (value.wrapping_sub(1) % 17);
                if bit as u16 >= self.get(Field::StoryPhase(0)) {
                    self.set(Field::StoryPhase(0), bit as u16)
                }
                None
            }
            Service::SceneEntrance | Service::SceneLayout => {
                let scene = if entry == Service::SceneEntrance {
                    self.get(Field::Scene(0))
                } else {
                    value
                };
                let template = self
                    .world
                    .room
                    .as_ref()
                    .filter(|r| r.id == scene)
                    .map_or(scene, |r| r.base);
                Some(
                    self.rom
                        .u16(Asset::Scenes + template.wrapping_mul(9) as usize),
                )
            }
            Service::StoryPhase => Some(self.get(Field::StoryPhase(0)) & 255),
            Service::StopCountdown => {
                self.set(Field::CountdownSeconds(0), NONE);
                None
            }
            Service::StartCountdown => {
                self.set(Field::CountdownFrames(0), 0x0dd4);
                self.set(Field::CountdownSeconds(0), 0x1d);
                None
            }
            Service::CountdownUnexpired => Some(flag(
                self.get(Field::CountdownFrames(0)) | self.get(Field::CountdownSeconds(0)) != 0,
            )),
            Service::ReturnToTitle => {
                self.set(Field::LeaveEngine(0), NONE);
                None
            }
            Service::FinishEnding => {
                self.set(Field::StopEngine(0), NONE);
                None
            }
            Service::ArithmeticHalf => Some(((value as i16) >> 1) as u16),

            // Money and karma. Nuyen are 32 bits wide.
            Service::Earn => {
                let (low, carry) = self.get(Field::MoneyLow(0)).overflowing_add(value);
                self.set(Field::MoneyLow(0), low);
                if carry {
                    let high = self.get(Field::MoneyHigh(0)).wrapping_add(1);
                    self.set(Field::MoneyHigh(0), high);
                    if high == 0 {
                        self.set(Field::MoneyHigh(0), NONE);
                        self.set(Field::MoneyLow(0), NONE)
                    }
                }
                None
            }
            Service::LoseMoney => {
                if !self.take_nuyen(value) {
                    self.set(Field::MoneyLow(0), 0)
                }
                None
            }
            Service::Pay => Some(flag(self.take_nuyen(value))),
            Service::AddKarma => {
                let karma = self.get(Field::Karma(0));
                self.set(Field::Karma(0), karma.wrapping_add(value));
                None
            }
            Service::LoseKarma => {
                let karma = self.get(Field::Karma(0));
                self.set(Field::Karma(0), karma.saturating_sub(value));
                None
            }

            // Input, cursor and layers.
            Service::CursorX => Some(self.high(Field::PointerPosition(0)) as u16),
            Service::CursorY => Some(self.high(Field::PointerPosition(2)) as u16),
            Service::ButtonsHeld => Some(self.get(Field::Held(0))),
            Service::ButtonsPressed => Some(self.get(Field::Pressed(0))),
            Service::LeaderActor => Some(self.get(Field::Player(0))),
            Service::CloseMenus => {
                self.set(Field::CloseMenus(0), NONE);
                None
            }
            Service::ResetPlayerControls => {
                self.set(Field::Standing(0), NONE);
                for p in [
                    Field::AimingWeapon(0),
                    Field::AimingSpell(0),
                    Field::HitTicks(0),
                    Field::PartyAway(0),
                    Field::PlayerSelectable(0),
                ] {
                    self.set(p, 0)
                }
                None
            }
            Service::EnableLayers => {
                for (p, on) in [
                    (Field::MainLayers(0), value >= 0x8000),
                    (Field::SubLayers(0), value == 1),
                ] {
                    let layers = self.low(p) & !4;
                    self.set_low(p, layers | if on { 4 } else { 0 })
                }
                None
            }
            Service::SetWindowStyle => {
                self.set(Field::TextStyle(a), arg);
                None
            }
            Service::SetWindowMargins => {
                let mut right = self.get(Field::Argument(4));
                self.set(Field::Margin(a), arg);
                if right == 0 || right >= 0x8000 {
                    right = right
                        .wrapping_add(self.get(Field::Width(a)))
                        .wrapping_sub(2)
                }
                self.set(Field::RightMargin(a), right);
                None
            }

            // Lists of keywords, up to 255, and phone numbers, up to zero.
            Service::ForgetKeyword => {
                let mut p = 0;
                let found = loop {
                    let word = self.keyword(p);
                    p += 1;
                    if word == 255 {
                        break false;
                    }
                    if word == value as u8 {
                        break true;
                    }
                };
                // Close the gap, up to and with the end of the list.
                let mut word = 0;
                while found && word != 255 {
                    word = self.keyword(p);
                    self.set_keyword(p - 1, word);
                    p += 1;
                }
                Some(flag(found))
            }
            Service::AddPhoneNumber => {
                let mut p = 0;
                loop {
                    let number = self.get(Field::PhoneNumber(p));
                    if number == 0 {
                        self.set(Field::PhoneNumber(p + 2), 0);
                        self.set(Field::PhoneNumber(p), value);
                        break;
                    }
                    if number == value {
                        break;
                    }
                    p += 2
                }
                None
            }

            // Actors.
            Service::AnimationDone => Some(flag(self.get(Field::Pose(a)) == NONE)),
            Service::ResetLayer => {
                let flags = self.get(Field::Flags(a));
                if flags & 0x800 == 0 {
                    let layer = self.get(Field::Layer(a)) & 0x7ffe;
                    let front = if flags & 0x200 != 0 { 0x8001 } else { 1 };
                    self.set(Field::Layer(a), layer | front)
                }
                None
            }
            Service::DirectionToPlayer => Some(self.direction(a)),
            Service::FacePlayer => {
                let direction = self.direction(a);
                self.face(a, direction)?;
                None
            }
            Service::FaceActor => {
                if arg & 255 != 255 {
                    let direction = self.direction_to(a, arg as u32);
                    self.face(a, direction)?
                }
                None
            }
            Service::PauseActor | Service::ResumeActor => {
                let pause = entry == Service::PauseActor;
                let set = |v: u16, bit: u16| if pause { v | bit } else { v & !bit };
                let flags = self.get(Field::Flags(a));
                self.set(Field::Flags(a), set(flags, 0x400));
                let mut task = self.get(Field::ActorTask(a));
                while task < 96 {
                    let mask = self.get(Field::Status(task as u32));
                    if mask < 0x8000 {
                        self.set(Field::Status(task as u32), set(mask, 0x1000));
                        break;
                    }
                    task = self.get(Field::Prev(task as u32))
                }
                None
            }
            Service::AimAt | Service::LobAt | Service::LobAtMark => Some(self.aim(entry, a, arg)),

            // The party.
            Service::PlaceOnTrail => {
                self.place_on_trail(a)?;
                None
            }
            Service::PlaceInParty => {
                self.place_in_party(a)?;
                None
            }
            Service::FightsLeft => Some(match self.party_actor(value) {
                Some(p) => self.get(Field::Wage(p)),
                None => 0,
            }),
            Service::LeaveParty => {
                if let Some(mut p) = self.party_actor(value) {
                    let last = self.get(Field::PartyLast(0));
                    loop {
                        for table in [
                            Field::MemberScript,
                            Field::MemberObject,
                            Field::Wage,
                            Field::PartyActor,
                        ] {
                            let next = self.get(table(p + 2));
                            self.set(table(p), next)
                        }
                        p += 2;
                        if p >= last as u32 {
                            break;
                        }
                    }
                    self.set(Field::PartyLast(0), last.wrapping_sub(2))
                }
                None
            }
            Service::Heal => {
                self.heal(a, arg)?;
                self.draw_windows()?;
                None
            }
            Service::RestoreMagic => {
                self.restore_magic(a, arg)?;
                None
            }
            Service::RestoreParty => {
                self.restore_party();
                self.draw_windows()?;
                None
            }
            Service::GetBody | Service::GetMagic | Service::GetStrength | Service::GetCharisma => {
                let field = match entry {
                    Service::GetBody => 0,
                    Service::GetMagic => 1,
                    Service::GetStrength => 2,
                    _ => 4,
                };
                let object = self.get(Field::Item(a));
                let member = self.member(object);
                let sheet = self.member_sheet(member, field);
                Some(sheet.get(self, 0) as u16)
            }

            // Equipment and magic of the character shown.
            Service::IsArmed => Some(flag(PLAYER.get(self, Stat::Weapon) != NONE)),
            Service::WearArmor | Service::WieldWeapon => {
                let member = self.selected_member();
                let object = self.get(Field::Item(a));
                if entry == Service::WearArmor {
                    member.equip_armor(self, object, arg);
                    let chosen = self.get(Field::Focus(0));
                    let wearer = if chosen >= 0x8000 {
                        self.get(Field::Player(0))
                    } else {
                        self.get(Field::PointerTarget(0))
                    };
                    self.set(Field::Armor(wearer as u32), arg)
                } else {
                    member.wield(self, object);
                }
                None
            }
            Service::AddMagic | Service::SpendMagic => {
                let member = self.selected_member();
                let old = member.magic(self);
                if entry == Service::AddMagic {
                    member.set_magic(self, old.wrapping_add(value as u8));
                    None
                } else if self.debug.free_magic {
                    Some(NONE)
                } else if let Some(left) = old.checked_sub(value as u8) {
                    member.set_magic(self, left);
                    Some(NONE)
                } else {
                    // "Not enough magic", for 60 ticks.
                    for (i, v) in [11, 20, 19, 3, 0, 1, 60].into_iter().enumerate() {
                        self.set(Field::Argument(2 * i as u32), v)
                    }
                    self.message()?;
                    Some(0)
                }
            }
            Service::CastPlayerSpell => {
                let script = self.get(Field::SpellScript(0));
                let spell = self.get(Field::SpellRank(0));
                let v = Sheet::Player(spell as u32).get(self, 0) as u16;
                self.set(Field::Argument(0), v);
                self.spawn_script(script, None)?;
                None
            }
            Service::GiveObjectTo | Service::GiveTo => {
                let (object, record) = if entry == Service::GiveObjectTo {
                    (value, self.rom.object_record(value))
                } else {
                    (self.get(Field::Item(a)), self.actor_record(a))
                };
                record.transfer(self, object, arg);
                None
            }

            // Groups of actors.
            Service::HelicopterStart => {
                self.set(Field::Helicopter(0), value);
                self.set(Field::HelicopterAngle(0), 0x100);
                for p in [
                    Field::HelicopterTilt(0),
                    Field::SwayA(0),
                    Field::SwayB(0),
                    Field::GroupPhase(0),
                    Field::HelicopterTurn(0),
                ] {
                    self.set(p, 0)
                }
                self.reset_helicopter();
                None
            }
            Service::HelicopterReset => {
                self.reset_helicopter();
                None
            }
            Service::HelicopterMove => {
                self.move_helicopter()?;
                None
            }
            Service::HelicopterSway | Service::HelicopterSwayOpposite => {
                let (actor, angle, turn) = if entry == Service::HelicopterSway {
                    (Field::SwayActorA(0), Field::SwayA(0), 0)
                } else {
                    (Field::SwayActorB(0), Field::SwayB(0), 0x100)
                };
                self.set(actor, value);
                let v = self.turn(angle, 0x20);
                let z = self.sine(v + turn) / 8 + 0x160;
                self.set(Field::Z(a), z);
                None
            }
            Service::Orbit1
            | Service::Orbit2
            | Service::Orbit3
            | Service::Orbit4
            | Service::Orbit5
            | Service::Orbit6
            | Service::Orbit7
            | Service::Orbit8 => {
                let slot = match entry {
                    Service::Orbit1 => 0,
                    Service::Orbit2 => 2,
                    Service::Orbit3 => 4,
                    Service::Orbit4 => 6,
                    Service::Orbit5 => 8,
                    Service::Orbit6 => 10,
                    Service::Orbit7 => 12,
                    Service::Orbit8 => 14,
                    _ => unreachable!(),
                };
                let angle = self.turn(Field::GroupMember(slot), 8);
                let v = self.sine(angle) * 2;
                let z = if v < 0x28 { (0x28 - v) / 2 + 0x28 } else { v };
                self.set(Field::Z(a), z + 0x174);
                let x = self.sine(angle + 0x80) + 0x648;
                self.set(Field::X(a), x);
                None
            }
            Service::SerpentAimSpeed
            | Service::SerpentAimTurn
            | Service::SerpentAimPitch
            | Service::SerpentAimClimb => {
                let goal = match entry {
                    Service::SerpentAimSpeed => Field::PitchGoal(0),
                    Service::SerpentAimTurn => Field::HeadingGoal(0),
                    Service::SerpentAimPitch => Field::BendGoal(0),
                    _ => Field::ClimbGoal(0),
                };
                self.set(goal, value & 0x1fe);
                None
            }
            Service::SerpentStart => {
                self.start_serpent(value)?;
                None
            }
            Service::SerpentMove => {
                self.move_serpent();
                None
            }
            Service::SwarmStart => {
                self.start_swarm(value)?;
                None
            }
            Service::SwarmMove => {
                self.move_swarm(value, arg);
                None
            }
            Service::PulseBackdrop => {
                let angle = self.turn(Field::BackdropAngle(0), 0x10);
                let level = (self.sine(angle) as u8 >> 4).saturating_sub(1);
                for (setting, v) in [
                    (BlendColor, level | 0x20),
                    (BlendColor, 0xc0),
                    (BlendMode, 0x23),
                    (BlendSource, 0),
                ] {
                    self.devices.set(setting, v.into())
                }
                None
            }
            Service::FadeScreen => {
                // Negative steps fade in.
                self.start_fade(value.wrapping_neg());
                None
            }
            Service::RedrawScreen => {
                self.set(Field::SceneReady(0), 0);
                self.hide_cursor()?;
                self.draw_windows()?;
                None
            }
            Service::SceneArrival => {
                let arriving = self.get(Field::SceneReady(0));
                self.set(Field::Argument(0), arriving);
                self.draw_windows()?;
                None
            }
            Service::PlaySound => {
                self.sound_service()?;
                None
            }
            Service::SetSoundLevel => {
                self.music_volume(arg, value)?;
                None
            }
            Service::JoinParty => {
                self.join_party()?;
                None
            }
            // "Use on:" is not worth a flash when the answer is known.
            Service::Message if self.quick.is_some() && self.get(Field::Argument(12)) == 1 => {
                Some(0)
            }
            Service::Message => Some(self.message()?),
            Service::CloseMessages => {
                self.close_messages()?;
                None
            }
            Service::PrintNumber | Service::PrintLongNumber => {
                self.print_number(entry == Service::PrintLongNumber)?;
                None
            }
            _ => return Ok(false),
        };
        if let Some(value) = result {
            self.set(Field::Argument(0), value)
        }
        self.spend(cost(entry))?;
        Ok(true)
    }

    pub(crate) fn take_nuyen(&mut self, amount: u16) -> bool {
        let (low, borrow) = self.get(Field::MoneyLow(0)).overflowing_sub(amount);
        if borrow {
            let high = self.get(Field::MoneyHigh(0));
            if high == 0 {
                return false;
            }
            self.set(Field::MoneyHigh(0), high - 1)
        }
        self.set(Field::MoneyLow(0), low);
        true
    }

    /// Facing from one actor to another, clockwise from 0 to 7.
    fn direction_to(&mut self, a: u32, b: u32) -> u16 {
        let [dx, dy] = [Field::X, Field::Y]
            .map(|p: fn(u32) -> Field| self.get(p(b)).wrapping_sub(self.get(p(a))) as i16);
        let (x, y) = (dx.unsigned_abs(), dy.unsigned_abs());
        if y / 2 >= x {
            if dy < 0 { 4 } else { 0 }
        } else if x / 2 >= y {
            if dx < 0 { 6 } else { 2 }
        } else {
            match (dx < 0, dy < 0) {
                (false, false) => 1,
                (false, true) => 3,
                (true, true) => 5,
                (true, false) => 7,
            }
        }
    }
    fn direction(&mut self, a: u32) -> u16 {
        let player = self.get(Field::Player(0)) as u32;
        self.direction_to(a, player)
    }

    // Divide the way to the target by a flight time
    // that grows with the distance. A lob adds the climb gravity takes away.
    fn aim(&mut self, entry: Service, a: u32, arg: u16) -> u16 {
        let target = if entry == Service::LobAtMark {
            let base = self.place(Ref::Marks) + 1 + 6 * arg as u32;
            [0, 2, 4].map(|i| self.data16(base + i) << 2)
        } else {
            POSITION.map(|p| self.get(p(arg as u32)))
        };
        let mut way = [0u16; 3];
        let mut back = [false; 3];
        for (i, p) in POSITION.into_iter().enumerate() {
            let d = target[i].wrapping_sub(self.get(p(a))) as i16;
            way[i] = d.unsigned_abs();
            back[i] = d < 0;
            self.set(WORK[6 + i], target[i])
        }
        self.set(WORK[4], flag(back[2]));
        let (sum, carry) = way[2].overflowing_add(way[0]);
        let sum = sum.wrapping_add(way[1]).wrapping_add(carry as u16);
        let shift = if entry == Service::AimAt { 5 } else { 4 };
        let time = (sum >> shift).max(1);
        self.set(WORK[5], time / 2);
        for i in 0..3 {
            // The hardware divider takes the low byte only.
            let q = way[i].checked_div(time & 255).unwrap_or(NONE);
            let mut v = q ^ flag(back[i]);
            if v >= 0x8000 {
                v = v.wrapping_add(1)
            }
            if i == 2 && entry != Service::AimAt {
                v = v.wrapping_add(time / 2)
            }
            self.set(SPEED[i](a), v)
        }
        time
    }

    /// Search a word table downwards from an offset. -2 when it is not there,
    /// which the original goes on to use as an offset.
    fn search(&mut self, table: impl Fn(&mut Self, u32) -> u16, last: u16, value: u16) -> u16 {
        let mut i = last;
        loop {
            if table(self, i as u32) == value {
                return i;
            }
            i = i.wrapping_sub(2);
            if i >= 0x8000 {
                return i;
            }
        }
    }
    fn party_index(&mut self, object: u16) -> u16 {
        let last = self.get(Field::PartyLast(0));
        self.search(|g, i| g.get(Field::MemberObject(i)), last, object)
    }
    pub(crate) fn party_actor(&mut self, actor: u16) -> Option<u32> {
        let last = self.get(Field::PartyLast(0));
        if last >= 0x8000 {
            return None;
        }
        let i = self.search(|g, i| g.get(Field::PartyActor(i)), last, actor);
        (i < 0x8000).then_some(i as u32)
    }
    /// Index of a character in the tables with 13 entries.
    pub(crate) fn member(&mut self, object: u16) -> u32 {
        self.search(|g, i| g.data16(Asset::MemberObjects + i), 24, object) as u32
    }
    pub(crate) fn member_sheet(&mut self, member: u32, field: u16) -> Sheet {
        let base = self.data16(Asset::MemberSheets + member);
        let bank = self.data8(Asset::MemberSheetBanks + member);
        Sheet::decode(bank, base).from(field as u32)
    }
    /// The actor's place in the party, or the player and theirs.
    fn patient(&mut self, a: u32) -> Result<(u32, u32)> {
        let player = self.get(Field::Player(0)) as u32;
        for a in [a, player] {
            let object = self.get(Field::Item(a));
            if self.party_index(object) < 0x8000 {
                return Ok((a, self.member(object)));
            }
        }
        Err("the player is not in the party".into())
    }
    fn heal(&mut self, a: u32, amount: u16) -> Result {
        let (a, member) = self.patient(a)?;
        let sheet = self.member_sheet(member, 5);
        self.devices.elapse(24);
        let most = sheet.get(self, 0) as u16;
        let record = self.actor_record(a);
        if record.present() {
            let health = record.quantity(self) as u16;
            let health = health.wrapping_add(amount).min(most);
            record.set_quantity(self, health as u8)
        }
        Ok(())
    }
    fn restore_magic(&mut self, a: u32, amount: u16) -> Result {
        let (_, member) = self.patient(a)?;
        let sheet = self.member_sheet(member, 1);
        self.devices.elapse(8);
        let most = sheet.get(self, 0) as u16 * 10;
        let member = Member(member);
        let points = member.magic(self) as u16;
        member.set_magic(self, points.wrapping_add(amount).min(most) as u8);
        Ok(())
    }
    pub(crate) fn restore_party(&mut self) {
        for member in (0..=24u32).rev().step_by(2) {
            let sheet = self.member_sheet(member, 1);
            self.devices.elapse(24);
            let object = self.data16(Asset::MemberObjects + member);
            let record = self.rom.object_record(object);
            if !record.present() {
                continue;
            }
            let magic = sheet.get(self, 0);
            self.set_low(Field::Temp3(0), magic << 1);
            Member(member).set_magic(self, magic.wrapping_mul(10));
            self.devices.elapse(16);
            let health = sheet.get(self, 4);
            record.set_quantity(self, health)
        }
    }
    // Followers walk where the leader was some steps ago.
    fn place_on_trail(&mut self, a: u32) -> Result {
        let object = self.get(Field::Item(a));
        let member = self.party_index(object) as u32;
        let lag = self.data16(Asset::TrailLag + member);
        let mut i = self.get(Field::TrailHead(0)).wrapping_add(lag);
        if i >= 128 {
            i -= 128
        }
        let i = i as u32;
        let z = self.get(Field::TrailZ(i));
        if z == 0 {
            return Ok(());
        }
        self.set(Field::Z(a), z);
        for (p, q) in [
            (
                Field::X as fn(u32) -> Field,
                Field::TrailX as fn(u32) -> Field,
            ),
            (Field::Y, Field::TrailY),
        ] {
            let v = self.get(q(i));
            self.set(p(a), v)
        }
        let facing = self.get(Field::TrailFacing(i));
        self.face(a, facing)?;
        let pose = if self.get(Field::TrailStopped(0)) == 0 {
            2
        } else {
            0
        };
        self.set_pose(a, pose)
    }
    fn place_in_party(&mut self, a: u32) -> Result {
        let scene = self
            .world
            .room
            .as_ref()
            .map(|r| r.base)
            .unwrap_or_else(|| self.get(Field::Scene(0)))
            .wrapping_mul(9);
        let facing = self.rom.at(Asset::Scenes + 2 + scene as usize)[0] as u16;
        let object = self.get(Field::Item(a));
        let facing = match self.party_index(object) {
            2 => facing + 1,
            4 => facing.wrapping_sub(1),
            _ => facing,
        } & 7;
        for (field, table) in [
            (SPEED[0], Asset::PartyOffsetX),
            (SPEED[1], Asset::PartyOffsetY),
        ] {
            let v = self.rom.u16(table + 2 * facing as usize);
            self.set(field(a), v)
        }
        self.set_pose(a, 2)?;
        self.face(a, facing)
    }
}

impl Game<'_> {
    /// Half a sine wave and back, 0 to 255 over 512 steps.
    fn sine(&mut self, angle: u16) -> u16 {
        self.rom.at(Asset::Sine + (angle & CIRCLE) as usize)[0] as u16
    }
    fn turn(&mut self, p: Field, by: u16) -> u16 {
        let angle = self.get(p).wrapping_add(by) & CIRCLE;
        self.set(p, angle);
        angle
    }
    fn arguments(&mut self, values: [u16; 5]) {
        for (i, v) in values.into_iter().enumerate() {
            self.set(Field::Argument(2 * i as u32), v)
        }
    }
    fn center(&mut self, a: u32) -> [u16; 3] {
        let place = POSITION.map(|p| self.get(p(a)));
        for (p, v) in CENTER.into_iter().zip(place) {
            self.set(p, v)
        }
        place
    }

    fn reset_helicopter(&mut self) {
        self.set(Field::GroupCount(0), 0);
        self.set(Field::GroupTimer(0), 100);
        // These are angles of the orbiting spirits. The last three words reach
        // the counter of scripted steps and the center.
        for i in (0..26).step_by(2) {
            self.set(Field::GroupMember(i), 0x180)
        }
        for p in [
            Field::Elapsed(0),
            Field::GroupCenter(0),
            Field::GroupCenter(2),
        ] {
            self.set(p, 0x180)
        }
    }
    fn move_helicopter(&mut self) -> Result {
        // Meant to limit the speed to 20 either way, but the comparisons are
        // unsigned and always end at -20.
        self.set(Field::GroupPhase(0), 0xffec);
        let turn = self.get(Field::HelicopterTurn(0));
        let angle = self.turn(Field::HelicopterAngle(0), turn);
        let tilt = self.turn(Field::HelicopterTilt(0), 0xffec);
        let a = self.get(Field::Helicopter(0)) as u32;
        for (p, v) in [
            (Field::Z as fn(u32) -> Field, self.sine(tilt) / 2 + 0x160),
            (Field::X, self.sine(angle) + 0x680),
            (Field::Y, self.sine(angle + 0x80) + 0xac8),
        ] {
            self.set(p(a), v)
        }
        self.face(a, ((angle + 0x20) & CIRCLE) >> 6)?;
        // Eight passengers, one every eight ticks.
        let timer = self.get(Field::GroupTimer(0));
        if timer >= 0x8000 {
            return Ok(());
        }
        self.set(Field::GroupTimer(0), timer.wrapping_sub(1));
        if timer != 1 {
            return Ok(());
        }
        let n = self.get(Field::GroupCount(0));
        let script = self.rom.u16(Asset::HelicopterScripts + n as usize);
        self.arguments([0x78, 0x19b, 0x293, 0x65, script]);
        self.spawn_actor()?;
        let actor = self.get(Field::Argument(0));
        self.set(Field::GroupMember(16 + n as u32), actor);
        self.set(Field::GroupCount(0), n + 2);
        self.set(Field::GroupTimer(0), if n + 2 == 16 { NONE } else { 8 });
        Ok(())
    }

    // The head's handle carries the serpent's color in bit 7.
    fn start_serpent(&mut self, head: u16) -> Result {
        self.set(Field::GroupMember(8), head & 0xff7f);
        self.center((head & 0xff7f) as u32);
        let kind = if head & 0x80 != 0 { 0x106 } else { 0x8c };
        for i in (0..8).step_by(2) {
            let [x, y, z] = POSITION.map(|p| self.get(p(head as u32)) / 4);
            self.arguments([kind, x, y, z, 0x32e]);
            self.spawn_actor()?;
            let actor = self.get(Field::Argument(0)) & 255;
            self.set(Field::GroupMember(i), actor)
        }
        for p in [
            Field::SerpentBend(0),
            Field::SerpentClimb(0),
            Field::PitchGoal(0),
            Field::ClimbGoal(0),
            Field::SerpentHeading(0),
            Field::SerpentPitch(0),
        ] {
            self.set(p, 0)
        }
        self.set(Field::HeadingGoal(0), 0x100);
        self.set(Field::BendGoal(0), 0x100);
        Ok(())
    }
    // Lay the segments along a curve. Heading and pitch bend from one to the
    // next, and all four angles approach the values set by the script.
    fn move_serpent(&mut self) {
        let mut at = CENTER.map(|p| self.get(p));
        at[0] <<= 1;
        at[1] <<= 1;
        at[2] <<= 2;
        let mut heading = self.get(Field::SerpentHeading(0));
        let mut pitch = self.get(Field::SerpentPitch(0));
        let bend =
            [Field::SerpentBend(0), Field::SerpentClimb(0)].map(|p| match self.get(p) & CIRCLE {
                0x80 => 0x81,
                v => v,
            });
        for i in (0..10).step_by(2) {
            let a = self.get(Field::GroupMember(i)) as u32;
            let steps = [heading, heading.wrapping_add(0x80), pitch];
            for (k, angle) in steps.into_iter().enumerate() {
                at[k] = at[k].wrapping_add(self.sine(angle)).wrapping_sub(0x40);
                self.set(POSITION[k](a), at[k] >> [1, 1, 2][k])
            }
            heading = heading
                .wrapping_add(self.sine(bend[0]) / 4)
                .wrapping_sub(0x10);
            pitch = pitch
                .wrapping_add(self.sine(bend[1]) / 2)
                .wrapping_sub(0x20)
        }
        for (p, v) in POINT.into_iter().zip(at) {
            self.set(p, v)
        }
        self.set(Field::GroupRipple(0), heading);
        self.set(Field::GroupSwing(0), pitch);
        for (p, goal) in [
            (Field::SerpentBend(0), Field::BendGoal(0)),
            (Field::SerpentClimb(0), Field::ClimbGoal(0)),
            (Field::SerpentPitch(0), Field::PitchGoal(0)),
            (Field::SerpentHeading(0), Field::HeadingGoal(0)),
        ] {
            let (v, goal) = (self.get(p), self.get(goal));
            if v != goal {
                self.set(p, step(v, goal))
            }
        }
    }

    fn start_swarm(&mut self, leader: u16) -> Result {
        let a = leader & 0xfe;
        self.set(Field::GroupMember(24), a);
        let place = self.center(a as u32);
        let kind = if leader & 1 != 0 { 0xdf } else { 0x4d };
        for i in (0..24).step_by(2) {
            let script = self.rom.u16(Asset::SwarmScripts + i.min(8) as usize);
            self.arguments([kind, 0xa0, 0x17c, 0x40, script]);
            self.spawn_actor()?;
            let actor = self.get(Field::Argument(0)) & 255;
            self.set(Field::GroupMember(i), actor)
        }
        for (p, v) in GOAL.into_iter().zip(place) {
            self.set(p, v)
        }
        for p in [
            Field::GroupTimer(0),
            Field::GroupPhase(0),
            Field::SwarmUnused(0),
        ] {
            self.set(p, 0)
        }
        Ok(())
    }
    fn move_swarm(&mut self, retarget: u16, mark: u16) {
        if retarget == 1 {
            let base = self.place(Ref::Marks) + 1 + 6 * mark as u32;
            for (i, p) in GOAL.into_iter().enumerate() {
                let v = self.data16(base + 2 * i as u32) << 2;
                self.set(p, v)
            }
            return;
        }
        for i in 0..2 {
            let (v, goal) = (self.get(CENTER[i]), self.get(GOAL[i]));
            self.set(CENTER[i], step(v, goal))
        }
        let [x, mut y, z] = CENTER.map(|p| self.get(p));
        let mut wave = self.turn(Field::GroupTimer(0), 10);
        // The first height includes the carry of this addition.
        let mut carry = u16::from(self.get(Field::GroupPhase(0)) >= 8);
        let mut ripple = self.turn(Field::GroupPhase(0), 0xfff8);
        for i in (0..=24).step_by(2) {
            let a = self.get(Field::GroupMember(i)) as u32;
            let swing = self.sine(wave);
            self.set(Field::GroupSwing(0), swing);
            let height = swing + self.sine(ripple) + carry;
            carry = 0;
            y = y.wrapping_sub(24);
            for (p, v) in POSITION.into_iter().zip([x, y, height + 0xe8]) {
                self.set(p(a), v)
            }
            wave = wave.wrapping_add(0xffe) & CIRCLE;
            ripple = (ripple + 30) & CIRCLE
        }
        for (p, v) in POINT.into_iter().zip([x, y, z]) {
            self.set(p, v)
        }
        self.set(Field::HelicopterTurn(0), wave);
        self.set(Field::GroupRipple(0), ripple)
    }
}
/// Two closer to the goal. At the goal itself, two below.
fn step(v: u16, goal: u16) -> u16 {
    if v >= goal {
        v.wrapping_sub(2)
    } else {
        v.wrapping_add(2)
    }
}
/// Master clocks beyond the memory accesses made here, from the test below.
fn cost(entry: Service) -> u64 {
    match entry {
        Service::SpendMagic => 24,
        Service::LeaveParty => 50,
        Service::WieldWeapon => 58,
        Service::PauseActor | Service::ResumeActor => 88,
        Service::HelicopterSway => 104,
        Service::WearArmor => 120,
        Service::PulseBackdrop => 150,
        Service::HelicopterSwayOpposite => 152,
        Service::AddPhoneNumber => 196,
        Service::AdvanceStoryPhase => 232,
        Service::PlaceOnTrail => 256,
        Service::Orbit8 => 274,
        Service::Orbit1
        | Service::Orbit2
        | Service::Orbit3
        | Service::Orbit4
        | Service::Orbit5
        | Service::Orbit6
        | Service::Orbit7 => 292,
        Service::DirectionToPlayer => 490,
        Service::FacePlayer => 596,
        Service::PlaceInParty => 620,
        Service::FaceActor => 630,
        Service::GetMagic => 684,
        Service::GetBody => 704,
        Service::GetStrength => 724,
        Service::GiveTo => 748,
        Service::GetCharisma => 762,
        Service::Heal => 828,
        Service::HelicopterMove => 1154,
        Service::GiveObjectTo => 1182,
        Service::HelicopterReset => 1252,
        Service::RestoreMagic => 1300,
        Service::HelicopterStart => 1504,
        Service::AimAt => 1508,
        Service::LobAt => 1690,
        Service::ForgetKeyword => 1916,
        Service::LobAtMark => 2144,
        Service::CastPlayerSpell => 2924,
        Service::SerpentMove => 8592,
        Service::RestoreParty => 11496,
        Service::SwarmMove => 11654,
        Service::SerpentStart => 20202,
        Service::SwarmStart => 77708,
        _ => 0,
    }
}
