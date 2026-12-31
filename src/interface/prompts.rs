//! Modal script services, including the safehouse and karma menus.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::host::Fix;
use crate::interface::windows::{ListMode, Style, Words};
use crate::scripts::dispatch::Service;
use crate::state::tables::{KEYWORD_LIST, MENU_COUNTS, MENU_LABELS};
use crate::state::{Attribute, Field};

/// From this rank on, every gun always hits, also a target behind cover. The
/// original sells ranks up to 16 that do nothing more.
const FIREARMS_CAP: u16 = 9;

impl Game<'_> {
    /// Choose a topic to ask about in a conversation, by its place in the list
    /// of learned keywords.
    pub(crate) fn choose_topic(&mut self, conversation: u16) -> Result<u16> {
        // Learned keywords end in 255.
        let mark = self.host.settings.new_topics;
        let mut styles = vec![];
        let mut count = 0;
        loop {
            let keyword = self.keyword(count);
            if keyword == 255 {
                break;
            }
            KEYWORD_LIST.set_word(
                self,
                2 * count,
                self.rom.u16(Asset::Keywords + keyword as usize * 2),
            );
            styles.push(Style {
                bold: mark && self.unheard(conversation, keyword),
                text: None,
            });
            count += 1;
        }
        KEYWORD_LIST.set_word(self, 2 * count, 0);
        let choice = if count == 0 {
            0xffff
        } else {
            // Bold letters are a pixel wider.
            let win = self.window(6, 15, if mark { 15 } else { 14 }, 11)?;
            let place = (win, 1, 0);
            let row =
                self.styled_list(ListMode::Plain, place, KEYWORD_LIST.into(), 9, None, styles)?;
            self.close_window(win)?;
            row
        };
        if choice == 0xffff {
            self.set(Field::CloseMenus(0), choice)
        }
        Ok(choice)
    }
    pub(crate) fn prompt(&mut self, entry: Service) -> Result {
        match entry {
            Service::Confirm => {
                let (x, y) = (self.get(Field::Argument(0)), self.get(Field::Argument(2)));
                let win = self.window(x, y, 6, 4)?;
                let yes = self.choose(win, Asset::YesNoMenu, 2, None)? == 0;
                self.close_window(win)?;
                self.set(Field::Argument(0), if yes { 0xffff } else { 0 })
            }
            Service::SaveMenu => loop {
                let win = self.window(10, 10, 12, 5)?;
                self.set(Field::SaveWindow(0), win);
                let action = self.choose(win, Asset::TerminalMenu, 3, None)?;
                self.close_window(win)?;
                match action {
                    1 => self.save_menu()?,
                    2 => self.upgrades()?,
                    _ => break,
                }
            },
            _ => unreachable!(),
        }
        Ok(())
    }
    fn save_menu(&mut self) -> Result {
        if self.get(Field::CountdownSeconds(0)) < 0x8000 {
            let win = self.window(10, 10, 14, 6)?;
            self.label(0x7098)?;
            self.dismiss()?;
            return self.close_window(win);
        }
        let win = self.window(10, 10, 12, 5)?;
        self.set(Field::SaveWindow(0), win);
        let row = self.choose(win, Asset::SaveMenu, 3, None)?;
        if matches!(row, 1 | 2) {
            self.store_slot(row - 1)?;
            self.mark(&format!("Saved slot {row}"));
            self.sound_effect(0x36, 255, 0xffff, 255)?;
        }
        self.close_window(win)
    }
    fn karma_balance(&mut self, win: u16) -> Result {
        self.clear_window(win)?;
        self.position(win, 0, 0);
        self.label(0x7155)?;
        self.position(win, 6, 0);
        let points = self.get(Field::Karma(0)) / 8;
        self.number(points)
    }
    fn upgrades(&mut self) -> Result {
        self.close_messages()?;
        self.hide_cursor()?;
        self.member_stats(0);
        let balance = self.window(3, 5, 11, 3)?;
        let menu = self.window(3, 8, 11, 6)?;
        self.set(Field::MainPanel(0), balance);
        self.set(Field::MainMenu(0), menu);
        self.karma_balance(balance)?;
        loop {
            self.clear_window(menu)?;
            let (table, n, label) = match self.choose(menu, Asset::UpgradeMenu, 4, None)? {
                1 => (Asset::AttributeUpgrades, 4, 0x74ce),
                2 => (Asset::SkillUpgrades, 4, 0x70fa),
                3 => (Asset::SpellUpgrades, 6, 0x70dd),
                _ => break,
            };
            let header = self.window(14, 5, 16, 3)?;
            let win = self.window(14, 8, 16, 9)?;
            self.set(Field::SubPanel(0), header);
            self.set(Field::SubMenu(0), win);
            self.position(header, 0, 0);
            self.label(label)?;
            let mut selected = 0;
            let mut previous = 0;
            loop {
                // Each table has three parallel arrays of words.
                let mut choices = vec![];
                MENU_LABELS.set_word(self, 0, 0x70c8);
                MENU_COUNTS.set_word(self, 0, 0);
                for i in 0..n {
                    let attr = Attribute::index_of(self.rom.u16(table + 2 * i))
                        .map(|i| Attribute::ALL[i])
                        .ok_or("invalid upgrade attribute")?;
                    let level = self.attribute(attr);
                    let cap = self.rank_cap(attr, self.rom.u16(table + 4 * n + 2 * i));
                    if level == 0 || level as u16 >= cap {
                        continue;
                    }
                    choices.push((attr, level));
                    let off = choices.len() as u32 * 2;
                    MENU_LABELS.set_word(self, off, self.rom.u16(table + 2 * n + 2 * i));
                    MENU_COUNTS.set_word(self, off, level as u16);
                }
                MENU_LABELS.set_word(self, 2 + 2 * choices.len() as u32, 0);
                if previous != choices.len() {
                    selected = 0;
                    previous = choices.len()
                }
                self.clear_window(win)?;
                let (labels, counts) = (Words::Table(MENU_LABELS), Words::Table(MENU_COUNTS));
                let mode = ListMode::Preselected(selected);
                selected = self.list(mode, (win, 1, 0), labels, 7, Some(counts))?;
                if matches!(selected, 0 | 0xffff) {
                    break;
                }
                let (attr, level) = choices[selected as usize - 1];
                if !self.buy_rank(attr, level) {
                    let notice = self.window(14, 2, 16, 3)?;
                    self.label(0x7159)?;
                    self.dismiss()?;
                    self.close_window(notice)?;
                } else if attr == Attribute::Body {
                    let hp = self.attribute(Attribute::MaxHealth);
                    self.set_attribute(Attribute::MaxHealth, hp.wrapping_add(10));
                    self.refresh_player(Service::Heal, 10)?;
                }
                self.karma_balance(balance)?;
            }
            self.close_window(win)?;
            self.close_window(header)?;
        }
        self.close_window(menu)?;
        self.close_window(balance)?;
        self.refresh_player(Service::Heal, 255)?;
        self.refresh_player(Service::RestoreMagic, 255)
    }
    /// The highest rank for sale. Whoever has a higher one keeps it.
    fn rank_cap(&self, attr: Attribute, original: u16) -> u16 {
        if attr == Attribute::Firearms && self.host.settings.fixes(Fix::Firearms) {
            original.min(FIREARMS_CAP)
        } else {
            original
        }
    }
    fn buy_rank(&mut self, attr: Attribute, level: u8) -> bool {
        let Some(left) = self.get(Field::Karma(0)).checked_sub(level as u16 * 8) else {
            return false;
        };
        self.set(Field::Karma(0), left);
        self.set_attribute(attr, level + 1);
        true
    }
    fn refresh_player(&mut self, entry: Service, amount: u16) -> Result {
        let player = self.get(Field::Player(0));
        self.set(Field::Argument(0), player);
        self.set(Field::Argument(2), amount);
        self.actor_service(entry)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs ROM assets"]
    fn useless_firearms_ranks_are_not_sold() {
        let mut g = crate::test_game(usize::MAX);
        g.host.settings.fixes.fill(true);
        g.host.settings.fixes[Fix::Firearms as usize] = false;
        assert_eq!(g.rank_cap(Attribute::Firearms, 16), 16);
        g.host.settings.fixes = Default::default();
        g.host.settings.fixes[Fix::Firearms as usize] = true;
        assert_eq!(g.rank_cap(Attribute::Firearms, 16), FIREARMS_CAP);
        assert_eq!(g.rank_cap(Attribute::Body, 20), 20);
    }
}
