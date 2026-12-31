//! Combat membership, targeting and weapon resolution. Actor handles are
//! offsets in the scene arrays. A negative last index means no combat.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::host::Fix;
use crate::host::input::Rumble;
use crate::scripts::dispatch::Service;
use crate::state::roster::{Member, Sheet, Stat};
use crate::state::tables::GROUPS;
use crate::state::{Byte, Field, POSITION, WORK};

// The shot being worked out. The original shares these with text drawing.
const WEAPON: Field = WORK[0];
const POWER: Field = WORK[1];
const AIM: Field = WORK[2];
const SHOOTING: Field = WORK[3];
const THROWING: Field = WORK[4];
const FIGHTING: Field = WORK[5];
/// What the service returns.
const OUTCOME: Field = WORK[6];
const SOURCE: Field = WORK[7];
const NONE: u16 = 0xffff;
/// Both records of Drake as the dragon that fights.
const DRAKES: [u16; 2] = [0x1474, 0x147b];
/// What Professor Pushkin has to be asked about.
const HEAD_COMPUTER: u8 = 0x14;

impl Game<'_> {
    // The original uses the previous seed and the number of the frame for both
    // output bytes. The latched beam feeds the lookup and the next seed.
    pub(crate) fn random_word(&mut self) -> Result {
        let seed = self.byte(Byte::RandomSeed);
        self.devices.elapse(80);
        self.devices.sync();
        let [column, line] = self.devices.seed_sample();
        self.devices.setting_time(2);
        let frame = self.get(Field::FrameNumber(0));
        let low = self.rom.at(Asset::RandomNumbers + seed as usize)[0] ^ frame as u8;
        let y = low ^ column;
        let high = self.rom.at(Asset::RandomNumbers + y as usize)[0] ^ (frame >> 8) as u8;
        let mut next = high ^ line;
        if next == seed {
            next = next.wrapping_add(1)
        }
        self.set(Field::Argument(0), u16::from_le_bytes([low, high]));
        self.set_byte(Byte::RandomSeed, next);
        self.devices.elapse(282);
        self.devices.sync();
        Ok(())
    }
    pub(crate) fn roll(&mut self, limit: u16) -> Result<u16> {
        if limit == 0 {
            return Ok(0);
        }
        let mask = u16::MAX >> limit.leading_zeros();
        self.set(Field::Argument(2), limit);
        self.set(Field::Argument(4), mask);
        loop {
            self.random_word()?;
            let n = self.get(Field::Argument(0)) & mask;
            if n < limit {
                self.set(Field::Argument(0), n);
                return Ok(n);
            }
        }
    }
    fn enemy_index(&mut self, actor: u16) -> Option<u16> {
        let last = self.get(Field::LastEnemy(0));
        if last >= 0x8000 {
            return None;
        }
        (0..=last)
            .step_by(2)
            .rev()
            .find(|&i| self.get(Field::EnemyActor(i as u32)) == actor)
    }
    fn enter_combat(&mut self, actor: u16) -> Result {
        let last = self.get(Field::LastEnemy(0)).wrapping_add(2);
        self.set(Field::LastEnemy(0), last);
        self.set(Field::EnemyActor(last as u32), actor);
        if last == 0 {
            let points = self.get(Field::Karma(0)) / 8;
            self.set(Field::CombatKarma(0), points);
            self.set(Field::CombatTrack(0), NONE);
            let current = self.get(Field::ActiveTrack(0));
            if self.get(Field::MusicSetting(0)) & 1 != 0 && current != 6 {
                self.set(Field::CombatTrack(0), current);
                self.play_music(6)?
            }
        }
        Ok(())
    }
    fn leave_combat(&mut self, actor: u16) -> Result {
        let Some(mut i) = self.enemy_index(actor) else {
            return Ok(());
        };
        let last = self.get(Field::LastEnemy(0));
        loop {
            let next = self.get(Field::EnemyActor(2 + i as u32));
            self.set(Field::EnemyActor(i as u32), next);
            i += 2;
            if i >= last {
                break;
            }
        }
        if self.get(Field::CombatEnding(0)) == 0 {
            self.set(Field::CombatEnding(0), NONE);
            let end = self.get(Field::PartyLast(0));
            if self.get(Field::PartyAway(0)) < 0x8000 && end < 0x8000 {
                for i in (0..=end).step_by(2) {
                    let wage = Field::Wage(i as u32);
                    let n = self.get(wage);
                    if n > 0 {
                        self.set(wage, n - 1)
                    }
                }
            }
        }
        self.set(Field::LastEnemy(0), last.wrapping_sub(2));
        if last != 0 {
            return Ok(());
        }
        let earned = (self.get(Field::Karma(0)) / 8).wrapping_sub(self.get(Field::CombatKarma(0)));
        if earned != 0 {
            self.set(Field::CombatKarma(0), earned);
            for (i, v) in [10, 2, if earned >= 10 { 10 } else { 9 }, 3, 0, 4, 120]
                .into_iter()
                .enumerate()
            {
                self.set(Field::Argument(i as u32 * 2), v)
            }
            let id = self.message()?;
            self.position(id, 0, 0);
            self.number(earned)?;
            self.label(0x7155)?;
            self.sound_effect(0x32, 255, NONE, 7)?
        }
        let track = if self.get(Field::MusicSetting(0)) & 2 == 0 {
            0
        } else {
            self.get(Field::CombatTrack(0))
        };
        if track < 0x8000 {
            self.play_music(track)?
        }
        Ok(())
    }
    fn visible_target(&mut self, actor: u16, target: u16) -> Result<bool> {
        Ok(self.sight(actor as u32, target as u32)?.is_some())
    }
    /// A new scene starts without a fight.
    pub(crate) fn reset_combat(&mut self) {
        self.set(Field::LastEnemy(0), 0xfffe);
        for p in [
            Field::CombatEnding(0),
            Field::Unknown1FEC(0),
            Field::FriendsHit(0),
        ] {
            self.set(p, 0)
        }
    }
    /// Turn towards the target, in one of eight directions.
    fn face_target(&mut self, a: u32, target: u32) -> Result {
        let mut apart = |p: fn(u32) -> Field, size: Field, sign: Field| {
            let d = self.get(p(target)).wrapping_sub(self.get(p(a)));
            let negative = d >= 0x8000;
            self.set(size, (d as i16).unsigned_abs());
            self.set(sign, if negative { d } else { 0 });
            ((d as i16).unsigned_abs(), negative)
        };
        let ((dy, up), (dx, left)) = (
            apart(Field::Y, WORK[9], WORK[11]),
            apart(Field::X, WORK[8], WORK[10]),
        );
        let direction = if dy / 2 >= dx {
            if up { 4 } else { 0 }
        } else if dx / 2 >= dy {
            if left { 6 } else { 2 }
        } else {
            match (left, up) {
                (true, true) => 5,
                (true, false) => 7,
                (false, true) => 3,
                (false, false) => 1,
            }
        };
        self.set(Field::Argument(0), a as u16);
        self.set(Field::Argument(2), direction);
        self.drawing_time(4300)?;
        self.face(a, direction)
    }
    /// Look up the weapon in hand and let it be heard.
    fn draw_weapon(&mut self, a: u32) -> Result {
        let object = self.get(Field::Item(a));
        let member = self.member(object);
        let stats = self.data16(Asset::MemberSheets + member);
        let bank = self.data16(Asset::MemberSheetBanks + member);
        let sheet = Sheet::decode(bank as u8, stats);
        let [shoot, throw, fight] = [6, 7, 8].map(|i| sheet.get(self, i) as u16);
        let [kind, power, aim] =
            [Stat::Kind, Stat::Power, Stat::Aim].map(|stat| Member(member).get(self, stat) as u8);
        self.devices.elapse(8);
        self.set_low(THROWING, (bank >> 8) as u8);
        for (p, v) in [
            (SHOOTING, shoot),
            (THROWING, throw),
            (FIGHTING, fight.div_ceil(2)),
            (WEAPON, kind as u16),
            (POWER, power as u16),
            (AIM, aim as i8 as u16),
        ] {
            self.set(p, v)
        }
        self.drawing_time(900)?;
        let sound = match kind {
            0 => 12,
            1 => 0x40,
            6 => 14,
            _ => return Ok(()),
        };
        self.sound_effect(sound, 255, a as u16, 255)
    }
    /// Show a short animation at a place in quarter positions.
    fn spawn_flash(&mut self, kind: u16, at: [u16; 3], behavior: u16, pose: u16) -> Result {
        for (i, v) in [kind, at[0], at[1], at[2], behavior]
            .into_iter()
            .enumerate()
        {
            self.set(Field::Argument(2 * i as u32), v)
        }
        self.spawn_actor()?;
        let a = self.get(Field::Argument(0)) as u32;
        self.set(Field::Armor(a), pose);
        self.drawing_time(4000)
    }
    /// The shot strikes somewhere near the target.
    fn miss(&mut self, target: u32, source: u16) -> Result {
        self.set(SOURCE, source);
        let [x, y, z] = POSITION.map(|p| self.get(p(target)));
        let height = self.get(Field::ActorHeight(target)).wrapping_add(10) << 2;
        let z = self.roll(height)?.wrapping_add(z) >> 2;
        let side = 2 * self.roll(8)? as u32;
        let [pose, dx, dy] = [Asset::MissPoses, Asset::MissOffsetX, Asset::MissOffsetY]
            .map(|p| self.data16(p + side));
        let at = [(x >> 2).wrapping_add(dx), (y >> 2).wrapping_add(dy), z];
        self.spawn_flash(0xe6, at, 0x80, pose)
    }
    /// Wear down an enemy, or anger someone who is not one.
    pub(crate) fn damage(&mut self, target: u32, power: u16, source: u16) -> Result {
        self.set(Field::Argument(0), power);
        let flags = self.get(Field::Flags(target));
        if flags & 0x2000 == 0 {
            if flags & 0x8000 != 0 {
                self.hurt_friend()?
            }
            return Ok(());
        }
        self.set(SOURCE, source);
        let roll = self.roll(power)?;
        let armor = self.low(Field::Armor(target));
        let mut loss = (roll as u8).wrapping_add(1).wrapping_sub(armor);
        let mut fatal = false;
        if self.debug.invincible || self.debug.one_hit {
            if self.party_actor(target as u16).is_some() {
                if self.debug.invincible {
                    loss = 0
                }
            } else if self.debug.one_hit {
                fatal = true;
                loss = (loss as i8).max(1) as u8
            }
        }
        let place = |g: &mut Self| POSITION.map(|p| g.get(p(target)) >> 2);
        let height = self.get(Field::ActorHeight(target));
        self.drawing_time(300)?;
        if loss as i8 > 0 {
            let record = self.actor_record(target);
            let mut left = 0;
            if record.present() {
                left = record.quantity(self).saturating_sub(loss);
                if fatal {
                    left = 0
                }
                record.set_quantity(self, left)
            }
            if left == 0 {
                let task = self.get(Field::ActorTask(target));
                if task >= 0x8000 {
                    // The original writes past the end of its table here,
                    // into the groups of the scenery.
                    let low = if !record.present() { loss } else { 0 };
                    let past = (task as u32 + 2).wrapping_sub(0x10000);
                    GROUPS.set_word(self, past, roll & 0xff00 | low as u16)
                } else {
                    self.report_death(task);
                    self.set(OUTCOME, NONE)
                }
            }
            let [x, y, z] = place(self);
            let z = z.wrapping_add(height).wrapping_add(4);
            let amount = (roll & 0xff00 | loss as u16).wrapping_sub(1);
            self.spawn_flash(0xa1, [x, y, z], 0x10f, amount)?
        }
        if source < 0x8000 {
            let z = self.get(Field::Z(target)).wrapping_add(height) >> 1;
            let z = z.wrapping_add(height) >> 1;
            let side = 2 * self.get(Field::Facing(source as u32)) as u32;
            let shift = self.data16(Asset::HurtShifts + side);
            let pose = self.data16(Asset::HurtPoses + side);
            let [x, y, _] = place(self);
            let at = [x.wrapping_add(shift), y.wrapping_add(shift), z];
            self.spawn_flash(0xe7, at, 0x80, pose)?
        }
        if target as u16 == self.get(Field::Player(0)) {
            self.host.rumble(Rumble::Hit);
            self.sound_effect(0x20, 255, target as u16, 7)?;
            self.set(Field::HitTicks(0), 11);
            self.draw_windows()?
        }
        Ok(())
    }
    /// Tell the script that waits for it that its actor has no health left.
    fn report_death(&mut self, mut task: u16) {
        while self.get(Field::Status(task as u32)) >= 0x8000 {
            task = self.get(Field::Prev(task as u32))
        }
        let events = self.get(Field::Events(task as u32));
        self.set(Field::Events(task as u32), events | 0x800)
    }
    /// For the debug menu. Everyone the party is fighting, and how many.
    pub(crate) fn defeat_enemies(&mut self) -> Result<u16> {
        let last = self.get(Field::LastEnemy(0));
        if last >= 0x8000 {
            return Ok(0);
        }
        for i in (0..=last as u32).step_by(2) {
            let enemy = self.get(Field::EnemyActor(i)) as u32;
            let record = self.actor_record(enemy);
            if record.present() {
                record.set_quantity(self, 0)
            }
            let task = self.get(Field::ActorTask(enemy));
            if task < 0x8000 {
                self.report_death(task)
            }
        }
        Ok(last / 2 + 1)
    }
    /// Hurting friends brings a warning first, and costs karma later.
    fn hurt_friend(&mut self) -> Result {
        let count = self.get(Field::FriendsHit(0)).wrapping_add(1);
        self.set(Field::FriendsHit(0), count);
        let karma = self.get(Field::Karma(0));
        let (place, text) = match count {
            4 => ([6, 6, 20, 4], 0x74f8),
            8 if karma >= 8 => ([4, 4, 25, 4], 0x7510),
            8 => {
                self.set(Field::Karma(0), 0);
                self.set(Field::FriendsHit(0), 0);
                self.set(OUTCOME, 1);
                return Ok(());
            }
            _ => return Ok(()),
        };
        let [x, y, w, h] = place;
        let id = self.window(x, y, w, h)?;
        self.label(text)?;
        for _ in 0..30 {
            self.next_vblank()?
        }
        self.dismiss()?;
        self.close_window(id)?;
        if count == 8 {
            self.set(Field::Karma(0), karma - 8);
            self.set(Field::FriendsHit(0), 0)
        }
        self.set(OUTCOME, 1);
        Ok(())
    }
    // Everything breakable within 24 pixels takes the damage.
    fn explode(&mut self, center: u32, damage: u16) -> Result {
        self.set(WEAPON, center as u16);
        self.set(POWER, damage);
        for a in (0..88u32).step_by(2).rev() {
            if self.get(Field::Kind(a)) >= 0x8000 || self.get(Field::Flags(a)) < 0x8000 {
                continue;
            }
            let near = POSITION.into_iter().all(|p| {
                let d = self.get(p(a)).wrapping_sub(self.get(p(center)));
                (d as i16).unsigned_abs() < 0x60
            });
            if near {
                self.damage(a, damage, NONE)?
            }
        }
        self.drawing_time(5400)
    }
    fn target(&mut self, entry: Service, actor: u16) -> Result<u16> {
        if self.get(Field::Flags(actor as u32)) & 4 == 0 {
            return Ok(NONE);
        }
        let enemy = entry == Service::PickEnemyTarget;
        let last = if enemy {
            self.get(Field::LastEnemy(0))
        } else if self.get(Field::PartyAway(0)) != 0 {
            0
        } else {
            self.get(Field::PartyLast(0))
        };
        // A scene can start before there is a player. The original then
        // still rolls, over a list that is much too long.
        if last >= 0x8000 && enemy {
            return Ok(NONE);
        }
        if entry == Service::NearestPartyTarget {
            let (mut closest, mut best) = (NONE, NONE);
            // Without a party the original still looks at one entry, at -2.
            let first = if last >= 0x8000 { last } else { 0 };
            for i in (first..=last).step_by(2).rev() {
                let other = self.get(Field::PartyActor(i as u32));
                let mut dist = 0u16;
                for p in POSITION {
                    dist = dist.wrapping_add(
                        self.get(p(other as u32))
                            .abs_diff(self.get(p(actor as u32))),
                    )
                }
                if dist < best
                    && self.get(Field::Flags(other as u32)) & 0x1000 == 0
                    && self.visible_target(actor, other)?
                {
                    best = dist;
                    closest = other
                }
            }
            return Ok(closest);
        }
        let index = if !enemy && self.get(Field::PartyAway(0)) != 0 {
            0
        } else {
            self.roll(last / 2 + 1)?.wrapping_mul(2)
        };
        self.set(Field::Argument(0), actor);
        // Unmapped addresses read the last operand byte from the bus.
        if index >= 88 {
            self.data8(Asset::AimRange);
        }
        let other = self.get(if enemy {
            Field::EnemyActor(index as u32)
        } else {
            Field::PartyActor(index as u32)
        });
        if other >= 88 {
            self.data8(Asset::AimRangeCheck);
        }
        let flags = self.get(Field::Flags(other as u32));
        if flags & 0x1000 != 0 || enemy && flags & 4 == 0 || !self.visible_target(actor, other)? {
            Ok(NONE)
        } else {
            Ok(other)
        }
    }
    fn shoot(&mut self, entry: Service, source: u16, aim: u16) -> Result<u16> {
        self.set(OUTCOME, 0);
        let player = entry == Service::PlayerShoot;
        let shooter = if player {
            self.get(Field::Player(0))
        } else {
            source
        };
        if entry != Service::Shoot {
            self.draw_weapon(shooter as u32)?;
            // Blades and what is thrown do not recoil.
            if player && matches!(self.get(WEAPON), 0..=3 | 6) {
                self.host.rumble(Rumble::Shot)
            }
        } else {
            if aim >= 0x8000 {
                return Ok(0);
            }
            let skill = self.get(Field::Argument(4));
            for p in [THROWING, FIGHTING, SHOOTING] {
                self.set(p, skill)
            }
            for (dst, src) in [(WEAPON, 6), (POWER, 8), (AIM, 10)] {
                let v = self.get(Field::Argument(src));
                self.set(dst, v)
            }
        }
        let target = if player {
            self.get(Field::PointerTarget(0))
        } else {
            aim
        };
        if player && (self.get(Field::Focus(0)) >= 0x8000 || target >= 0x8000) {
            return Ok(0);
        }
        let Some(cover) = self.sight(shooter as u32, target as u32)? else {
            return Ok(if player { 1 } else { NONE });
        };
        if cover {
            let skill = self.get(SHOOTING);
            self.set(SHOOTING, skill.saturating_sub(2))
        }
        if player {
            let flags = self.get(Field::Flags(target as u32));
            self.set(Field::Flags(target as u32), flags | 16)
        } else {
            self.face_target(shooter as u32, target as u32)?
        }
        let weapon = self.get(WEAPON);
        let ranged = weapon < 4 || weapon == 6;
        let close = POSITION.into_iter().all(|p| {
            (self
                .get(p(target as u32))
                .wrapping_sub(self.get(p(shooter as u32))) as i16)
                .unsigned_abs()
                < 64
        });
        let mut hit = false;
        if ranged || close {
            let roll = self.roll(8)? + 1;
            let (base, skill) = if ranged {
                (2, SHOOTING)
            } else if weapon == 5 {
                (3, THROWING)
            } else {
                (2, FIGHTING)
            };
            // SBC propagates a borrow to the following subtraction.
            let (r, borrow) = roll.overflowing_sub(base);
            let (r, under) = r.overflowing_sub(self.get(skill).wrapping_add(borrow as u16));
            hit = r.wrapping_sub(self.get(AIM)).wrapping_sub(under as u16) >= 0x8000;
            if hit && weapon == 5 {
                let power = self.get(POWER).wrapping_add(self.get(THROWING) / 2);
                self.set(POWER, power)
            }
        }
        if hit {
            let power = self.get(POWER);
            self.damage(target as u32, power, shooter)?
        } else {
            self.miss(target as u32, shooter)?
        }
        Ok(self.get(OUTCOME))
    }
    pub(crate) fn combat_service(&mut self, entry: Service, a: u32, arg: u16) -> Result<bool> {
        let actor = a as u16;
        let result = match entry {
            Service::BeginCombat => {
                self.enter_combat(actor)?;
                None
            }
            Service::EndCombat => {
                self.leave_combat(actor)?;
                // His script only gets here when he is dead. Without the keyword
                // there is no way on from Professor Pushkin.
                if self.host.settings.fixes(Fix::HeadComputer)
                    && DRAKES.contains(&self.get(Field::Item(a)))
                {
                    self.learn(HEAD_COMPUTER)?
                }
                None
            }
            Service::NextEnemy => {
                let last = self.get(Field::LastEnemy(0));
                let index = if actor >= 0x8000 {
                    last
                } else {
                    self.enemy_index(actor).unwrap_or(last).wrapping_sub(2)
                };
                Some(if index >= 0x8000 {
                    NONE
                } else {
                    self.get(Field::EnemyActor(index as u32))
                })
            }
            Service::IsEnemy => Some(if self.enemy_index(actor).is_some() {
                NONE
            } else {
                0
            }),
            Service::EnemiesInSight => {
                let last = self.get(Field::LastEnemy(0));
                let any = last < 0x8000
                    && (0..=last).step_by(2).any(|i| {
                        let target = self.get(Field::EnemyActor(i as u32));
                        self.get(Field::Flags(target as u32)) & 0x1004 == 4
                    });
                Some(if any { NONE } else { 0 })
            }
            Service::CanShootEnemy => Some(
                if self.get(Field::Flags(a)) & 4 != 0
                    && self.get(Field::Flags(arg as u32)) & 0x1004 == 4
                    && self.enemy_index(arg).is_some()
                    && self.visible_target(actor, arg)?
                {
                    NONE
                } else {
                    0
                },
            ),
            Service::PickPartyTarget | Service::NearestPartyTarget | Service::PickEnemyTarget => {
                Some(self.target(entry, actor)?)
            }
            Service::PlayerShoot | Service::MemberShoot | Service::Shoot => {
                Some(self.shoot(entry, actor, arg)?)
            }
            Service::RandomBelow => Some(self.roll(actor)?),
            Service::Explode => {
                self.explode(a, arg)?;
                None
            }
            _ => {
                return Ok(self.small_service(entry, a, arg)? || self.cursor_service(entry, a)?);
            }
        };
        if let Some(value) = result {
            self.set(Field::Argument(0), value)
        }
        self.spend(160)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::controls::tests::club;

    fn actor(g: &mut Game, object: u16) -> Option<u32> {
        (0..88)
            .step_by(2)
            .find(|&a| g.get(Field::Kind(a)) < 0x8000 && g.get(Field::Item(a)) == object)
    }
    /// Go to a scene late in the story and let it start. The other fixes are the
    /// opposite of this one.
    fn visit(scene: u16, fix: Fix, fixed: bool) -> Game<'static> {
        let mut g = club();
        g.host.settings.fixes.fill(!fixed);
        g.host.settings.fixes[fix as usize] = fixed;
        g.debug.invincible = true;
        g.set(Field::StoryPhase(0), 16);
        g.load_scene(scene).unwrap();
        let now = g.host.time();
        while g.host.time() < now + 200 {
            g.tick().unwrap();
        }
        g
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn dead_drake_teaches_the_head_computer() {
        for fixed in [false, true] {
            let mut g = visit(0x121, Fix::HeadComputer, fixed);
            assert!(actor(&mut g, DRAKES[0]).is_some());
            assert!(!g.knows(HEAD_COMPUTER));
            // He is not alone.
            assert_eq!(g.defeat_enemies(), Ok(2));
            let now = g.host.time();
            while g.get(Field::Scene(0)) != 0x38 {
                assert!(g.host.time() < now + 2000, "Drake is still there");
                g.tick().unwrap();
            }
            assert_eq!(g.knows(HEAD_COMPUTER), fixed);
        }
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn dark_blade_sells_the_vest() {
        const BUY_EVENT: u16 = 0x20;
        for fixed in [false, true] {
            let mut g = visit(0x17c, Fix::Vest, fixed);
            let case = actor(&mut g, 0x104c).expect("no case with the vest");
            let mut task = g.get(Field::ActorTask(case));
            while g.get(Field::Status(task as u32)) >= 0x8000 {
                task = g.get(Field::Prev(task as u32))
            }
            let waits = g.get(Field::Status(task as u32));
            assert_eq!(waits & BUY_EVENT != 0, fixed, "{waits:04X}");
        }
    }
}
