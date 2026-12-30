//! In-game character, inventory, magic, equipment, skills, cyberware
//! and party screens. IDs are offsets in the game's string/object tables.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::scripts::dispatch::Service;
use crate::state::roster::{Member, Sheet, Stat};
use crate::state::tables::{MENU_COUNTS, MENU_LABELS, MENU_OBJECTS};
use crate::state::{Attribute, Field, POSITION};

const EXIT: u16 = 0x70c8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Category {
    Items,
    Magic,
    Weapon,
    Armor,
    Skills,
    Cyber,
}
impl Game<'_> {
    fn roster_index(&self, object: u16) -> Result<u32> {
        (0..26)
            .step_by(2)
            .rev()
            .find(|i| self.rom.u16(Asset::MemberObjects + *i) == object)
            .map(|v| v as u32)
            .ok_or_else(|| format!("unknown party member {object:04X}"))
    }
    pub(crate) fn member_stats(&mut self, idx: u32) -> Sheet {
        let ptr = self.rom.u16(Asset::MemberSheets + idx as usize);
        let bank = self.rom.at(Asset::MemberSheetBanks + idx as usize)[0];
        let sheet = Sheet::decode(bank, ptr);
        self.show_sheet(sheet);
        sheet
    }
    fn menu_volume(&mut self, value: u16) -> Result {
        self.sound_command(2, value)
    }
    pub(crate) fn pause(&mut self, entry: Service) -> Result {
        let shortcut = entry == Service::Shortcut;
        self.quick = None;
        let requested = self.get(Field::Argument(0));
        self.set(Field::Shortcut(0), if shortcut { 0xffff } else { 0 });
        self.menu_volume(0x2f2f)?;
        self.set(Field::MenuOpen(0), 0xffff);
        self.close_messages()?;
        let mut actor = if entry == Service::CharacterMenu {
            requested
        } else if self.get(Field::Focus(0)) < 0x8000 {
            self.get(Field::PointerTarget(0))
        } else {
            self.get(Field::Player(0))
        };
        let last = self.get(Field::PartyLast(0));
        let selected_id = self.get(Field::Item(actor as u32));
        if last >= 0x8000
            || !(0..=last)
                .step_by(2)
                .any(|i| self.get(Field::MemberObject(i as u32)) == selected_id)
        {
            actor = self.get(Field::Player(0))
        }
        let id = self.get(Field::Item(actor as u32));
        let idx = self.roster_index(id)?;
        let object_state = self.actor_record(actor as u32);
        let stamina = object_state.quantity(self);
        self.set(Field::MenuHealth(0), stamina as u16);
        self.set(Field::MenuObject(0), id);
        self.set(Field::MenuActor(0), actor);
        self.set(Field::MenuMember(0), idx as u16);
        self.hide_cursor()?;
        self.plain_colors();
        let stats = self.member_stats(idx);
        let portrait = if idx == 0 && self.attribute(Attribute::Sunglasses) != 0 {
            0x4c
        } else {
            self.rom.u16(Asset::MemberPortraits + idx as usize)
        };
        self.set(Field::Portrait(0), portrait);
        self.set(
            Field::Cyberware(0),
            self.rom.u16(Asset::MemberCyberware + idx as usize),
        );
        self.set(Field::CloseMenus(0), 0);
        let panel = self.window(2, 2, 30, 26)?;
        self.set(Field::MainPanel(0), panel);
        let max_mp = stats.get(self, 1) as u16 * 10;
        for (offset, attr) in [(6, 0), (4, 1), (2, 2), (0, 4)] {
            let row = self.rom.u16(Asset::PanelRows + offset);
            self.position(panel, 1, row);
            self.label(self.rom.u16(Asset::PanelLabels + offset))?;
            self.position(panel, 10, row);
            let value = stats.get(self, attr);
            self.number(value as u16)?;
        }
        self.position(panel, 12, 11);
        self.number(stamina as u16)?;
        self.label(0x714e)?;
        let max_hp = stats.get(self, 5);
        self.number(max_hp as u16)?;
        self.position(panel, 12, 12);
        let mp = Member(idx).magic(self);
        self.number(mp as u16)?;
        self.label(0x714e)?;
        self.number(max_mp)?;
        self.advance_sheet(stats.from(6));
        if id == 0x8b2 {
            self.position(panel, 1, 16);
            self.label(0x7155)?;
            self.position(panel, 10, 16);
            let karma = self.get(Field::Karma(0));
            self.number(karma / 8)?;
            self.position(panel, 1, 18);
            self.label(0x7151)?;
            self.position(panel, 10, 18);
            for (arg, source) in [(2, Field::MoneyLow(0)), (4, Field::MoneyHigh(0))] {
                let v = self.get(source);
                self.set(Field::Argument(arg), v)
            }
            self.print_number(true)?;
            self.position(panel, 1, 20);
            self.label(0x74c2)?;
        }
        self.position(panel, 1, 21);
        self.label(0x7163)?;
        self.position(panel, 1, 22);
        self.label(0x70f6)?;
        self.show_equipment()?;
        self.character_portrait()?;
        self.mark("Character menu");
        if shortcut {
            self.inventory(Category::Items, true)?
        } else {
            let menu = self.window(21, 3, 8, 9)?;
            self.set(Field::MainMenu(0), menu);
            loop {
                let section = match self.choose(menu, Asset::CharacterMenu, 7, None)? {
                    1 => Category::Items,
                    2 => Category::Magic,
                    3 => Category::Weapon,
                    4 => Category::Armor,
                    5 => Category::Skills,
                    6 => Category::Cyber,
                    _ => break,
                };
                self.mark(&format!("Character {section:?}"));
                match section {
                    Category::Magic => self.magic(false)?,
                    Category::Skills => self.skills()?,
                    Category::Cyber => self.cyber()?,
                    _ => self.inventory(section, false)?,
                }
                if self.get(Field::CloseMenus(0)) != 0 {
                    break;
                }
            }
            self.close_window(menu)?;
        }
        self.close_portraits()?;
        self.close_window(panel)?;
        self.set(Field::MenuOpen(0), 0);
        self.mark("Character menu closed");
        self.menu_volume(0x7f7f)
    }
    fn inventory(&mut self, section: Category, shortcut: bool) -> Result {
        let kind = match section {
            Category::Items => 0,
            Category::Weapon => 1,
            Category::Armor => 2,
            _ => unreachable!(),
        };
        self.set(Field::InventoryKind(0), kind);
        self.set(Field::SubPanel(0), 0xffff);
        let owner = self.get(Field::MenuObject(0));
        let mut window = None;
        loop {
            let mask = self.get(Field::StoryPhase(0)) & 127;
            let mut rows = vec![(EXIT, 0, 0)];
            for item in self.inventory_items(owner, mask, kind) {
                let quantity = if item.quantity == 1 {
                    0
                } else {
                    item.quantity as u16
                };
                rows.push((item.label, quantity, item.id));
            }
            MENU_LABELS.set_word(self, 0, EXIT);
            MENU_COUNTS.set_word(self, 0, 0);
            if rows.len() == 1 && !shortcut {
                // After the last item is used the original returns here with
                // its cleared window still allocated.
                return Ok(());
            }
            if rows.len() > 65 {
                return Err("inventory has too many entries for its list".into());
            }
            for (i, &(label, count, object)) in rows.iter().enumerate() {
                let index = i as u32 * 2;
                MENU_LABELS.set_word(self, index, label);
                MENU_COUNTS.set_word(self, index, count);
                if i > 0 {
                    MENU_OBJECTS.set_word(self, index, object)
                }
            }
            MENU_LABELS.set_word(self, rows.len() as u32 * 2, 0);
            let win = match window {
                Some(w) => w,
                None => {
                    let w = self.window(14, 15, 15, 8)?;
                    self.set(Field::SubPanel(0), w);
                    window = Some(w);
                    w
                }
            };
            let choice = self.choose(win, MENU_LABELS, 6, Some(MENU_COUNTS))?;
            if choice == 0xffff {
                self.set(Field::CloseMenus(0), 0xffff);
                break;
            }
            if choice == 0 {
                break;
            }
            let object = rows[choice as usize].2;
            self.mark(&format!("Use object ${object:04X}"));
            self.use_item(object)?;
            if self.get(Field::CloseMenus(0)) != 0 {
                break;
            }
            self.clear_window(win)?;
        }
        if let Some(win) = window {
            self.close_window(win)?
        }
        Ok(())
    }
    /// The spell, armor and weapon in use.
    fn show_equipment(&mut self) -> Result {
        let panel = self.get(Field::MainPanel(0));
        let player = self.get(Field::MenuActor(0)) == self.get(Field::Player(0));
        if player {
            self.position(panel, 10, 20);
            let spell = self.get(Field::SpellName(0));
            self.label(spell)?
        }
        let member = self.selected_member();
        let armor = member.get(self, Stat::Armor);
        let weapon = member.get(self, Stat::Weapon);
        let mut rating = member.get(self, Stat::Rating) as u8;
        if player && self.attribute(Attribute::DermalArmor) != 0 {
            rating = rating.wrapping_add(2)
        }
        for row in [21, 22] {
            self.position(panel, 10, row);
            self.label(0x70bf)?;
            self.position(panel, 10, row);
            if row == 21 {
                self.object_name(weapon)?
            } else {
                self.number(rating as u16)?;
                self.object_name(armor)?
            }
        }
        Ok(())
    }
    /// The name of an object, or of none.
    fn object_name(&mut self, object: u16) -> Result {
        let name = if object < 0x8000 {
            let kind = self.rom.u16(Asset::Objects + 3 + object as usize);
            self.rom.u16(Asset::Kinds + 6 * kind as usize)
        } else {
            0x716c
        };
        self.label(name)
    }
    fn use_item(&mut self, object: u16) -> Result {
        self.spawn_item(object)?;
        self.item_task()?;
        if self.get(Field::CloseMenus(0)) == 0 {
            self.show_equipment()?
        }
        Ok(())
    }
    /// An item in use is an actor with a script where its owner is.
    pub(crate) fn spawn_item(&mut self, object: u16) -> Result {
        let actor = self.get(Field::MenuActor(0)) as u32;
        let p = Asset::Objects + object as usize;
        for (coord, arg) in POSITION.into_iter().zip([2, 4, 6]) {
            let n = self.get(coord(actor));
            self.set(Field::Argument(arg), n / 4)
        }
        let flags = self.rom.at(p)[0] as u16;
        self.set(Field::Local9(0), flags);
        self.set(Field::Local8(0), self.rom.u16(p + 1));
        self.set(Field::Argument(0), self.rom.u16(p + 3));
        self.set(Field::Argument(8), self.rom.u16(p + 5));
        self.spawn_actor()?;
        let slot = self.get(Field::Argument(0)) as u32;
        self.set(Field::Item(slot), object);
        self.set(Field::Layer(slot), (flags & 0xc0).rotate_left(9));
        let record = self.rom.object_record(object);
        self.set(Field::Record(slot), record.0);
        Ok(())
    }
    fn item_task(&mut self) -> Result {
        self.set(Field::ItemDone(0), 0);
        self.run_head()?;
        if self.get(Field::CloseMenus(0)) == 0 {
            if self.get(Field::ItemDone(0)) != 0 {
                self.uncover_windows()?;
                self.character_portrait()?
            }
            if (0..4).any(|i| self.get(Field::MessageWindow(2 * i)) < 0x8000) {
                self.dismiss()?;
                self.close_messages()?;
            }
        }
        Ok(())
    }
    pub(crate) fn magic(&mut self, cast: bool) -> Result {
        self.set(Field::CastingAllowed(0), if cast { 0xffff } else { 0 });
        let base = self.shown_sheet();
        let mut spells = vec![];
        for i in 6..12 {
            let rank = base.get(self, i) as u16;
            if rank == 0 {
                continue;
            }
            let k = i as usize * 2;
            let name = self
                .rom
                .u16(Asset::SpellNames + k + 12 * (rank as usize - 1));
            MENU_LABELS.set_word(self, 2 + spells.len() as u32 * 2, name);
            spells.push((rank, i, k));
        }
        if !spells.is_empty() {
            MENU_LABELS.set_word(self, 0, EXIT);
            MENU_LABELS.set_word(self, 2 + spells.len() as u32 * 2, 0);
            let w = self.window(11, 15, 18, spells.len() as u16 + 3)?;
            self.set(Field::SubPanel(0), w);
            match self.choose(w, MENU_LABELS, 7, None)? {
                0xffff => self.set(Field::CloseMenus(0), 0xffff),
                0 => {}
                row => {
                    let (rank, i, k) = spells[row as usize - 1];
                    self.set(Field::Argument(0), rank);
                    if self.get(Field::MenuActor(0)) == self.get(Field::Player(0)) {
                        self.set(
                            Field::SpellScript(0),
                            self.rom.u16(Asset::PlayerSpellScripts + k),
                        );
                        if let Sheet::Player(index) = base.from(i) {
                            self.set(Field::SpellRank(0), index as u16)
                        }
                        self.set(
                            Field::SpellName(0),
                            self.rom.u16(Asset::PlayerSpellNames + k),
                        );
                    } else if cast {
                        self.spawn_script(self.rom.u16(Asset::SpellScripts + k), None)?;
                        self.item_task()?;
                    }
                }
            }
            self.close_window(w)?;
        }
        if !cast {
            self.show_equipment()?
        }
        Ok(())
    }
    fn skills(&mut self) -> Result {
        let stats = self.shown_sheet();
        let mut rows = vec![];
        for i in 0..6 {
            let rank = stats.get(self, i);
            if rank != 0 {
                rows.push((self.rom.u16(Asset::SkillNames + 2 * i as usize), rank))
            }
        }
        if !rows.is_empty() {
            let w = self.window(13, 12, 15, rows.len() as u16 + 2)?;
            self.set(Field::SubPanel(0), w);
            for (row, (label, rank)) in rows.into_iter().enumerate() {
                self.position(w, 0, row as u16);
                self.label(label)?;
                self.position(w, 11, row as u16);
                self.number(rank as u16)?;
            }
            self.dismiss()?;
            if self.get(Field::Pressed(0)) & 0x2000 != 0 {
                self.set(Field::CloseMenus(0), 0xffff)
            }
            self.close_window(w)?;
        }
        Ok(())
    }
    fn cyber(&mut self) -> Result {
        let mut rows = vec![];
        if self.get(Field::MenuObject(0)) == 0x8b2 {
            rows.extend([0x74dd, 0x05b4]);
            for (flag, label) in [
                (Attribute::DermalArmor, 0x74d5),
                (Attribute::Leadership, 0x74e5),
                (Attribute::WiredReflexes, 0x74ed),
            ] {
                if self.attribute(flag) != 0 {
                    rows.push(label)
                }
            }
        } else if self.get(Field::Cyberware(0)) != 0 {
            rows.push(0x05b4)
        }
        if !rows.is_empty() {
            let w = self.window(17, 16, 12, rows.len() as u16 + 2)?;
            for (row, label) in rows.into_iter().enumerate() {
                self.position(w, 0, row as u16);
                self.label(label)?
            }
            self.dismiss()?;
            self.close_window(w)?;
        }
        Ok(())
    }
    pub(crate) fn party_status(&mut self) -> Result {
        self.mark("Party status");
        self.hide_cursor()?;
        self.close_messages()?;
        let count = if self.get(Field::PartyAway(0)) == 0 {
            self.get(Field::PartyLast(0)) / 2 + 1
        } else {
            1
        };
        if count > 13 {
            return Err("invalid party size".into());
        }
        let win = self.window(1, 1, 30, count + 4)?;
        self.set(Field::MainPanel(0), win);
        self.label(0x7537)?;
        for i in 0..count {
            let actor = self.get(Field::PartyActor(i as u32 * 2)) as u32;
            let id = self.get(Field::MemberObject(i as u32 * 2));
            let idx = self.roster_index(id)?;
            let stats = self.member_stats(idx);
            let object = self.actor_record(actor);
            let hp = object.quantity(self);
            let max_hp = stats.get(self, 5);
            let mp = Member(idx).magic(self);
            let max_mp = stats.get(self, 1) as u16 * 10;
            self.position(win, 0, i + 2);
            self.label(self.rom.u16(Asset::MemberNames + idx as usize))?;
            for (col, value, max) in [(11, hp, max_hp as u16), (20, mp, max_mp)] {
                self.position(win, col, i + 2);
                self.number(value as u16)?;
                self.position(win, col + 3, i + 2);
                self.label(0x714e)?;
                self.number(max)?
            }
            self.set(Field::MenuMember(0), idx as u16);
            self.set(Field::MenuHealth(0), hp as u16);
            self.advance_sheet(stats.from(1));
        }
        self.dismiss()?;
        self.close_window(win)
    }
}
