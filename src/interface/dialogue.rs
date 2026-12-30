//! Conversations. In a record, the first four bytes select portrait data and music. Each response
//! contains a topic, record length, flags, new topics, optional script and text.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::interface::windows::{ListMode, Style, Words};
use crate::scripts::dispatch::Service;
use crate::state::{Attribute, Field, KEYWORDS};

const LIMIT: u32 = KEYWORDS as u32;

#[cfg(test)]
#[test]
#[ignore = "needs ROM assets"]
fn full_keyword_list_round_trips() {
    let mut game = crate::test_game(usize::MAX);
    game.set_keyword(0, 255);
    for id in (0..64).rev() {
        game.learn(id).unwrap();
    }
    for id in [0, 63, 64, 65, 255] {
        game.learn(id).unwrap();
    }
    let image = game.devices.save_image();
    let saved = &image[image.len() - 65..];
    assert!(saved[..64].iter().copied().eq(0..64));
    assert_eq!(saved[64], 255);
    game.set_keyword(0, 255);
    game.devices.load_image(&image);
    assert!((0..64).all(|id| game.knows(id)));
    assert!(!game.knows(64));
    game.set_keyword(64, 0);
    assert_eq!(game.keyword(64), 255);
    assert_eq!(game.keyword(65), 255);
}

pub(crate) fn record(g: &Game, id: u16) -> Place {
    Asset::SceneryData + g.rom.u16(Asset::ConversationIndex + 2 * id as usize) as usize
}
impl Game<'_> {
    // The scan stops at the terminator before comparing the word.
    pub(crate) fn knows(&mut self, word: u8) -> bool {
        (0..LIMIT)
            .map(|p| self.keyword(p))
            .take_while(|&b| b != 255)
            .any(|b| b == word)
    }
    // Keep the learned words sorted and ended by 255. What follows the end
    // has no meaning.
    pub(crate) fn learn(&mut self, mut word: u8) -> Result {
        if word as u32 >= LIMIT - 1 {
            return Ok(());
        }
        let mut p = 0;
        while p < LIMIT {
            let b = self.keyword(p);
            if b != 255 && b == word {
                return Ok(());
            }
            if b >= word {
                break;
            }
            p += 1;
        }
        while p < LIMIT {
            if p == LIMIT - 1 && word != 255 {
                return Err("keyword list full".into());
            }
            let old = self.keyword(p);
            self.set_keyword(p, word);
            if word == 255 {
                return Ok(());
            }
            word = old;
            p += 1;
        }
        Err("unterminated keyword list".into())
    }
    pub(crate) fn conversation_call(&mut self, entry: Service) -> Result {
        let arg = self.get(Field::Argument(0));
        match entry {
            Service::LearnKeyword => self.learn(arg as u8)?,
            Service::KnowsKeyword => {
                let known = self.knows(arg as u8);
                self.set(Field::Argument(0), if known { 0xffff } else { 0 })
            }
            Service::Say | Service::SayMore => {
                let win = self.get(Field::Local1(0));
                if entry == Service::Say {
                    self.clear_window(win)?;
                    self.position(win, 0, 0)
                }
                self.set(Field::Argument(0), win);
                self.label(self.rom.u16(Asset::Messages + arg as usize * 2))?;
            }
            Service::Converse => {
                let id = self.get(Field::Argument(2));
                self.conversation(arg, id)?
            }
            _ => unreachable!(),
        }
        Ok(())
    }
    fn reply(&mut self, base: Place, win: u16, actor: u16, topic: u8) -> Result {
        self.clear_window(win)?;
        self.position(win, 0, 0);
        let mut p = base + 4;
        let mut fallback = None;
        while self.rom.at(p)[0] != 0xf8 {
            let tag = self.rom.at(p)[0];
            if tag == topic {
                fallback = Some(p);
                break;
            }
            if tag == 0xfd && fallback.is_none() {
                fallback = Some(p)
            }
            let len = self.rom.at(p + 1)[0] as usize;
            if len < 4 {
                return Err(format!("invalid response at {p:?}"));
            }
            p += 1 + len;
        }
        let Some(p) = fallback else { return Ok(()) };
        let flags = self.rom.at(p + 2)[0];
        let count = (flags & 15) as usize;
        for i in 0..count {
            self.learn(self.rom.at(p + 3 + i)[0])?
        }
        let data = p + 3 + count;
        let script = flags & 128 != 0;
        self.set(Field::Argument(0), win);
        self.label(self.rom.u16(data + if script { 2 } else { 0 }))?;
        self.mark(&format!("Conversation topic {topic:02X}"));
        if script {
            self.set(Field::Argument(0), actor);
            self.spawn_script(self.rom.u16(data), None)?;
            self.run_head()?
        }
        Ok(())
    }
    /// A reply in a conversation that a mod registered.
    fn scripted_reply(&mut self, script: u16, win: u16, actor: u16, topic: u8) -> Result {
        self.mark(&format!("Conversation {script:04X} topic {topic:02X}"));
        self.set(Field::Local1(0), win);
        self.set(Field::Argument(0), actor);
        self.set(Field::Argument(2), topic as u16);
        self.spawn_script(script, None)?;
        self.run_head()
    }
    fn conversation(&mut self, actor: u16, id: u16) -> Result {
        self.plain_colors();
        self.set(Field::CloseMenus(0), 0);
        self.set(Field::Local7(0), actor);
        self.hide_cursor()?;
        let borrowed = self
            .scripts
            .as_ref()
            .and_then(|s| s.conversation_portrait(id));
        let base = record(self, borrowed.unwrap_or(id));
        self.devices.elapse(24);
        self.close_messages()?;
        let flags = self.rom.at(base + 3)[0] as u16;
        self.set(Field::TalkFlags(0), flags);
        let music = flags & 127;
        let old = self.get(Field::ActiveTrack(0));
        let track = self.rom.u16(Asset::ConversationMusic + music as usize * 2);
        let change = music != 0 && self.get(Field::MusicSetting(0)) & 1 != 0 && old != track;
        if change {
            self.play_music(track)?
        }
        let text = self.window(1, 1, 30, 13)?;
        self.set(Field::Local1(0), text);
        // Leave room for the portrait.
        self.set(Field::Margin(text as u32), 84);
        self.set(Field::RightMargin(text as u32), 20);
        let actions = self.window(1, 14, 30, 13)?;
        self.set(Field::Local2(0), actions);
        self.devices.set_sprite_tiles(64);
        self.set(Field::PaletteCount(0), 0);
        let player = if self.attribute(Attribute::Sunglasses) != 0 {
            76
        } else {
            75
        };
        self.unpack_portrait(record(self, player))?;
        self.left_portrait()?;
        self.unpack_portrait(base)?;
        self.right_portrait(flags & 128 != 0)?;
        self.uncover_portraits()?;
        let reply = |g: &mut Self, topic: u8| match borrowed {
            Some(_) => g.scripted_reply(id, text, actor, topic),
            None => g.reply(base, text, actor, topic),
        };
        if borrowed.is_none() {
            self.hear(id, 0xff)
        }
        reply(self, 0xff)?;
        for _ in 0..if self.quick_text() { 0 } else { 61 } {
            self.next_vblank()?
        }
        let mut bold = false;
        loop {
            // Talk is bold until the player has heard it.
            let was_bold = bold;
            bold = self.host.settings.new_topics && borrowed.is_none() && self.talk_is_new(id);
            if was_bold && !bold {
                // Bold letters are wider than what replaces them.
                self.clear_window(actions)?
            }
            let talk = Style { bold, text: None };
            let action = self.styled_list(
                ListMode::Plain,
                (actions, 2, 4),
                Words::Asset(Asset::ConversationMenu.into()),
                3,
                None,
                vec![Style::default(), talk],
            )?;
            if action == 0xffff {
                self.set(Field::CloseMenus(0), 0xffff)
            }
            if action == 0 || self.get(Field::CloseMenus(0)) != 0 {
                break;
            }
            let topic = if action == 1 {
                0xfe
            } else {
                if self.keyword(0) == 255 {
                    continue;
                }
                let row = self.choose_topic(id)?;
                if self.get(Field::CloseMenus(0)) != 0 {
                    break;
                }
                self.keyword(row as u32)
            };
            if borrowed.is_none() {
                self.hear(id, topic)
            }
            reply(self, topic)?;
            if self.get(Field::CloseMenus(0)) != 0 {
                break;
            }
        }
        self.close_portraits()?;
        self.close_window(actions)?;
        self.close_window(text)?;
        if change && old < 0x8000 {
            self.play_music(old)?
        }
        Ok(())
    }
}
