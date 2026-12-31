//! Persistent roster. A member handle is an even offset in the character
//! directory. The four active party positions have a different lifetime.
use crate::Game;
use crate::assets::{Asset, Place};
use crate::host::Fix;
use crate::state::save::Slot;
use crate::state::{Attribute, Field, State};

const MEMBERS: usize = 13;
const DEFAULTS: Asset = Asset::MemberEquipment;

#[derive(Default)]
pub(crate) struct Roster([Loadout; MEMBERS]);

#[derive(Default)]
struct Loadout {
    armor: u16,
    rating: u8,
    weapon: u16,
    kind: u8,
    power: u8,
    aim: u8,
    magic: u8,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Member(pub u32);
pub(crate) const PLAYER: Member = Member(0);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Stat {
    Armor,
    Rating,
    Weapon,
    Kind,
    Power,
    Aim,
    Magic,
}
use Stat::*;

impl Stat {
    fn word(self) -> bool {
        matches!(self, Armor | Weapon)
    }
    fn access(self, m: &mut Loadout, write: Option<u16>) -> u16 {
        if let Some(v) = write {
            match self {
                Armor => m.armor = v,
                Rating => m.rating = v as u8,
                Weapon => m.weapon = v,
                Kind => m.kind = v as u8,
                Power => m.power = v as u8,
                Aim => m.aim = v as u8,
                Magic => m.magic = v as u8,
            }
        }
        self.read(m)
    }
    fn read(self, m: &Loadout) -> u16 {
        match self {
            Armor => m.armor,
            Rating => m.rating as u16,
            Weapon => m.weapon,
            Kind => m.kind as u16,
            Power => m.power as u16,
            Aim => m.aim as u16,
            Magic => m.magic as u16,
        }
    }
}
impl Roster {
    pub(crate) fn exchange(&mut self, slot: &mut Slot) {
        for m in &mut self.0 {
            slot.word(&mut m.armor);
            slot.byte(&mut m.rating);
            slot.word(&mut m.weapon);
            slot.byte(&mut m.kind);
            slot.byte(&mut m.power);
            slot.byte(&mut m.aim)
        }
        self.0.iter_mut().for_each(|m| slot.byte(&mut m.magic))
    }
    /// The list has one member too few for `Game::unequip`. In its place the
    /// original finds the spell points of the first eight.
    fn past_end(&mut self, stat: Stat, write: Option<u16>) -> u16 {
        let at = match stat {
            Armor => 0,
            Rating => 2,
            Weapon => 3,
            Kind => 5,
            Power => 6,
            Aim => 7,
            Magic => return 0,
        };
        if let Some(v) = write {
            self.0[at].magic = v as u8;
            if stat.word() {
                self.0[at + 1].magic = (v >> 8) as u8
            }
        }
        let high = if stat.word() { self.0[at + 1].magic } else { 0 };
        u16::from_le_bytes([self.0[at].magic, high])
    }
}

impl Member {
    fn access(self, g: &mut Game, stat: Stat, write: Option<u16>) -> u16 {
        let access = |s: &mut State| match s.roster.0.get_mut(self.0 as usize / 2) {
            Some(m) => stat.access(m, write),
            None => s.roster.past_end(stat, write),
        };
        if stat.word() {
            g.devices.word_time(access)
        } else {
            g.devices.byte_time(|s| access(s) as u8) as u16
        }
    }
    pub(crate) fn get(self, g: &mut Game, stat: Stat) -> u16 {
        self.access(g, stat, None)
    }
    pub(crate) fn set(self, g: &mut Game, stat: Stat, v: u16) {
        self.access(g, stat, Some(v));
    }
    pub(crate) fn magic(self, g: &mut Game) -> u8 {
        self.get(g, Magic) as u8
    }
    pub(crate) fn set_magic(self, g: &mut Game, v: u8) {
        self.set(g, Magic, v as u16)
    }
    pub(crate) fn equip_armor(self, g: &mut Game, id: u16, rating: u16) {
        self.set(g, Armor, id);
        self.set(g, Rating, rating);
    }
    pub(crate) fn wield(self, g: &mut Game, id: u16) {
        self.set(g, Weapon, id);
        for (i, stat) in [Kind, Power, Aim].into_iter().enumerate() {
            let v = g.low(Field::Argument(2 + 2 * i as u32));
            self.set(g, stat, v as u16);
        }
    }
}
/// Attributes and skills of a character, from one of them on. The player's can
/// grow. Those of the others are in the original.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Sheet {
    /// Place of the first one in `Attribute::ALL`.
    Player(u32),
    /// The asset with them.
    Companion(Place),
}
impl Sheet {
    /// The sheet that an asset refers to.
    pub(crate) fn decode(bank: u8, place: u16) -> Self {
        match (bank, Attribute::index_of(place)) {
            (0x7e, Some(i)) => Self::Player(i as u32),
            _ => Self::Companion(Place::linked(bank, place)),
        }
    }
    /// The rest of the sheet, from an attribute on.
    pub(crate) fn from(self, i: u32) -> Self {
        match self {
            Self::Player(first) => Self::Player(first + i),
            Self::Companion(asset) => Self::Companion(asset + i),
        }
    }
    pub(crate) fn get(self, g: &mut Game, i: u32) -> u8 {
        match self.from(i) {
            Self::Player(i) => g.attribute(Attribute::ALL[i as usize]),
            Self::Companion(asset) => g.data8(asset),
        }
    }
}
impl Game<'_> {
    /// Choose the character whose sheet the menus show.
    pub(crate) fn show_sheet(&mut self, sheet: Sheet) {
        self.devices.state().sheet = sheet;
        self.devices.elapse(24)
    }
    /// Go on to a later part of that sheet.
    pub(crate) fn advance_sheet(&mut self, sheet: Sheet) {
        self.devices.state().sheet = sheet;
        self.devices.elapse(16)
    }
    pub(crate) fn shown_sheet(&mut self) -> Sheet {
        self.devices.elapse(24);
        self.devices.state().sheet
    }
    pub(crate) fn selected_member(&mut self) -> Member {
        Member(self.get(Field::MenuMember(0)) as u32)
    }
    pub(crate) fn reset_roster(&mut self) {
        for i in 0..MEMBERS as u32 {
            let from = DEFAULTS + 8 * i;
            for (at, stat) in [
                (0, Armor),
                (2, Rating),
                (3, Weapon),
                (5, Kind),
                (6, Power),
                (7, Aim),
            ] {
                let v = if stat.word() {
                    self.data16(from + at)
                } else {
                    self.data8(from + at) as u16
                };
                Member(2 * i).set(self, stat, v)
            }
        }
        for i in 0..MEMBERS as u32 {
            let v = self.data8(Asset::MemberMagic + i);
            Member(2 * i).set_magic(self, v)
        }
    }
    pub(crate) fn unequip(&mut self, object: u16) {
        let fixed = self.host.settings.fixes(Fix::DefaultWeapons);
        // The original's first iteration actually tests the first bytes of the
        // magic table, for which there is no default equipment.
        let count = MEMBERS as u32 + u32::from(!fixed);
        for i in (0..count).rev() {
            let member = Member(i * 2);
            let default = DEFAULTS + 8 * i;
            if member.get(self, Armor) == object {
                let id = self.data16(default);
                let rating = self.data8(default + 2);
                member.equip_armor(self, id, rating as u16);
                return;
            }
            if member.get(self, Weapon) == object {
                // The original accidentally repeats the weapon ID over the stats.
                let id = self.data16(default + 3);
                let stats = if fixed {
                    [5, 6, 7].map(|at| self.data8(default + at) as u16)
                } else {
                    [id, id >> 8, id]
                };
                member.set(self, Weapon, id);
                for (stat, v) in [Kind, Power, Aim].into_iter().zip(stats) {
                    member.set(self, stat, v)
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs ROM assets"]
    fn default_weapons_get_their_stats_back() {
        let mut g = crate::test_game(usize::MAX);
        for fixed in [false, true] {
            g.host.settings.fixes.fill(!fixed);
            g.host.settings.fixes[Fix::DefaultWeapons as usize] = fixed;
            for i in 0..MEMBERS as u32 {
                g.reset_roster();
                let member = Member(2 * i);
                let stats = [Weapon, Kind, Power, Aim];
                let before = stats.map(|stat| member.get(&mut g, stat));
                // Any weapon that nobody has at first.
                let other = 0x1b5f;
                for (stat, v) in stats.into_iter().zip([other, 0, 20, 6]) {
                    member.set(&mut g, stat, v)
                }
                g.unequip(other);
                let after = stats.map(|stat| member.get(&mut g, stat));
                assert_eq!(after[0], before[0]);
                assert_eq!(after == before, fixed, "member {i}: {after:?}");
            }
        }
    }
}
