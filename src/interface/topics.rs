//! Which replies the player has heard, to point out those that are new. Not part
//! of the original.
use crate::Game;
use crate::assets::Place;
use crate::interface::dialogue::record;
use crate::state::save::{PAYLOAD, STRIDE};

const CONVERSATIONS: usize = 0x8b;
const END: u8 = 0xf8;
/// The reply to everything a person knows nothing about.
const UNKNOWN: u8 = 0xfd;
/// The original leaves the end of a slot alone. The marks go there, after this
/// and the slot's checksum: when the original saves again, they no longer count.
const MAGIC: [u8; 4] = *b"SJT2";
/// Marks for topics only, from before there were any for Talk.
const OLD_MAGIC: [u8; 4] = *b"SJT1";
const MARKS: usize = PAYLOAD + MAGIC.len() + 2;
const SIZE: usize = 40;
/// After the topics, two bits for each conversation.
const TALKS: usize = MARKS + SIZE;
const _: () = assert!(TALKS + CONVERSATIONS.div_ceil(4) <= STRIDE);
const TALK: u8 = 0xfe;
const GREETING: u8 = 0xff;
const TALKED: u8 = 1;
const GREETED: u8 = 2;

/// By conversation, a bit for each keyword, and whether the player has heard
/// Talk and the greeting.
pub(crate) struct Heard([u64; CONVERSATIONS], [u8; CONVERSATIONS]);
impl Default for Heard {
    fn default() -> Self {
        Self([0; CONVERSATIONS], [0; CONVERSATIONS])
    }
}

fn pack(four: &[u8]) -> u8 {
    four.iter().rev().fold(0, |all, v| all << 2 | v)
}

impl Game<'_> {
    /// Topics and records of a conversation.
    fn replies(&self, base: Place) -> Vec<(u8, &[u8])> {
        let mut replies = vec![];
        let mut p = base + 4;
        while self.rom.at(p)[0] != END {
            let len = self.rom.at(p + 1)[0] as usize;
            if len < 4 {
                break;
            }
            replies.push((self.rom.at(p)[0], &self.rom.at(p + 1)[..len]));
            p += 1 + len
        }
        replies
    }
    /// Keywords with a reply of their own, in the order of the saved marks.
    fn known_topics(&self, id: u16) -> Vec<u8> {
        let replies = self.replies(record(self, id));
        let topics = replies.into_iter().map(|r| r.0);
        topics.filter(|&t| t < 64).collect()
    }
    pub(crate) fn hear(&mut self, id: u16, topic: u8) {
        let id = id as usize;
        if id >= CONVERSATIONS {
            return;
        }
        match topic {
            0..64 => self.heard.0[id] |= 1 << topic,
            TALK => self.heard.1[id] |= TALKED,
            GREETING => self.heard.1[id] |= GREETED,
            _ => {}
        }
    }
    /// Whether a person has something to say on a topic that the player has not heard.
    pub(crate) fn unheard(&self, id: u16, topic: u8) -> bool {
        let Some(heard) = self.heard.0.get(id as usize) else {
            return false;
        };
        if topic >= 64 || heard >> topic & 1 != 0 {
            return false;
        }
        let replies = self.replies(record(self, id));
        let find = |topic| replies.iter().find(|r| r.0 == topic).map(|r| r.1);
        let reply = find(topic);
        reply.is_some() && reply != find(UNKNOWN)
    }
    /// Whether Talk brings up something that the player has not heard. A person
    /// can also just repeat the greeting, or have nothing to say.
    pub(crate) fn talk_is_new(&self, id: u16) -> bool {
        if self
            .heard
            .1
            .get(id as usize)
            .is_none_or(|h| h & TALKED != 0)
        {
            return false;
        }
        let replies = self.replies(record(self, id));
        let find = |topic| replies.iter().find(|r| r.0 == topic).map(|r| r.1);
        let reply = find(TALK);
        reply.is_some() && reply != find(UNKNOWN) && reply != find(GREETING)
    }
    /// Whether there is anything new to hear from a person: the greeting, Talk or
    /// a topic that the player can ask about.
    pub(crate) fn person_is_new(&mut self, id: u16) -> bool {
        let of_a_mod = |s: &crate::scripts::lua::Scripts| s.conversation_portrait(id).is_some();
        if self.scripts.as_ref().is_some_and(of_a_mod) {
            return false;
        }
        let Some(&heard) = self.heard.1.get(id as usize) else {
            return false;
        };
        heard & GREETED == 0
            || self.talk_is_new(id)
            || (0..64).any(|topic| self.unheard(id, topic) && self.knows(topic))
    }
    pub(crate) fn forget_heard(&mut self) {
        self.heard = Heard::default()
    }
    pub(crate) fn store_heard(&mut self, slot: usize, checksum: [u8; 2]) {
        let mut marks = [0u8; SIZE];
        let mut n = 0;
        for id in 0..CONVERSATIONS {
            for topic in self.known_topics(id as u16) {
                if let Some(byte) = marks.get_mut(n / 8) {
                    *byte |= ((self.heard.0[id] >> topic & 1) as u8) << (n % 8)
                }
                n += 1
            }
        }
        let talks: Vec<u8> = self.heard.1.chunks(4).map(pack).collect();
        let bytes = MAGIC.into_iter().chain(checksum).chain(marks).chain(talks);
        for (i, b) in bytes.enumerate() {
            self.devices.put_save_byte(slot * STRIDE + PAYLOAD + i, b)
        }
    }
    pub(crate) fn load_heard(&mut self, slot: usize) {
        self.forget_heard();
        let start = slot * STRIDE;
        let checksum = [0, 1].map(|i| self.devices.save_byte(start + i));
        let head: [u8; 6] = std::array::from_fn(|i| self.devices.save_byte(start + PAYLOAD + i));
        let current = head[..4] == MAGIC;
        if !current && head[..4] != OLD_MAGIC || head[4..] != checksum {
            return;
        }
        if current {
            for id in 0..CONVERSATIONS {
                let four = self.devices.save_byte(start + TALKS + id / 4);
                self.heard.1[id] = four >> (2 * (id % 4)) & 3
            }
        }
        let marks: [u8; SIZE] = std::array::from_fn(|i| self.devices.save_byte(start + MARKS + i));
        let mut n = 0;
        for id in 0..CONVERSATIONS as u16 {
            for topic in self.known_topics(id) {
                if marks.get(n / 8).is_some_and(|b| b >> (n % 8) & 1 != 0) {
                    self.hear(id, topic)
                }
                n += 1
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu of a conversation, as pixels.
    fn menu(id: u16, marked: bool, talk: bool) -> (Vec<u32>, bool) {
        let mut g = crate::play::controls::tests::club();
        g.host.settings.new_topics = marked;
        g.set_keyword(0, 255);
        let now = g.host.time();
        if talk {
            // Down to Talk, and use it.
            g.host.events = vec![(now + 150, 0x400), (now + 170, 0x8000)]
        }
        g.host.limit = now + 260;
        g.set(crate::state::Field::Argument(0), 2);
        g.set(crate::state::Field::Argument(2), id);
        assert!(g.person_is_new(id));
        let result = g.conversation_call(crate::scripts::dispatch::Service::Converse);
        assert_eq!(result, Err(String::new()));
        let pixels = crate::render::raster::pixels(g.devices.picture());
        // The lower window, at two pixels for each of the game's.
        (pixels[512 * 2 * 8 * 14..].to_vec(), g.talk_is_new(id))
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn talk_is_bold_while_it_is_new() {
        let mut g = crate::test_game(usize::MAX);
        let all = 0..CONVERSATIONS as u16;
        let own = |g: &Game, id| g.replies(record(g, id)).iter().any(|r| r.0 == TALK);
        let (new, rest): (Vec<_>, Vec<_>) = all.clone().partition(|&id| g.talk_is_new(id));
        let silent = rest.iter().filter(|&&id| !own(&g, id)).count();
        println!("{} new, {silent} silent, {} in all", new.len(), all.len());
        assert!(!new.is_empty() && !rest.is_empty());
        // A person stays new until everything known is heard.
        let (id, topic) = new
            .iter()
            .find_map(|&id| Some((id, (0..64).find(|&t| g.unheard(id, t))?)))
            .unwrap();
        g.set_keyword(0, 255);
        for heard in [GREETING, TALK] {
            assert!(g.person_is_new(id));
            g.hear(id, heard)
        }
        assert!(!g.talk_is_new(id) && !g.person_is_new(id));
        g.learn(topic).unwrap();
        assert!(g.person_is_new(id));
        g.hear(id, topic);
        assert!(!g.person_is_new(id));
        assert!(!g.person_is_new(0x5000));

        let (plain, fresh) = menu(new[0], false, false);
        let (bold, _) = menu(new[0], true, false);
        assert!(fresh && plain != bold);
        // Afterwards it looks as if it had never been bold.
        let (plain, fresh) = menu(new[0], false, true);
        let (after, _) = menu(new[0], true, true);
        assert!(!fresh && plain == after);
        // Without anything to say it is never bold.
        assert!(menu(rest[0], false, false).0 == menu(rest[0], true, false).0);
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn heard_topics_survive_a_slot() {
        let mut g = crate::test_game(usize::MAX);
        g.set_keyword(0, 255);
        let all: Vec<(u16, u8)> = (0..CONVERSATIONS as u16)
            .flat_map(|id| g.known_topics(id).into_iter().map(move |t| (id, t)))
            .collect();
        assert!(all.len() <= 8 * SIZE, "{}", all.len());
        // King and Negotiation, but nothing on Akimi.
        assert!(g.unheard(3, 0x1a) || g.known_topics(3).iter().any(|&t| g.unheard(3, t)));
        assert!(!g.unheard(6, 0));
        assert!(!g.unheard(0x5000, 0));
        for (id, topic) in all.iter().step_by(3) {
            g.hear(*id, *topic)
        }
        for id in (0..CONVERSATIONS as u16).step_by(3) {
            g.hear(id, TALK);
            g.hear(id + 1, GREETING)
        }
        let before = (g.heard.0, g.heard.1);
        g.store_slot(1).unwrap();
        g.store_slot(0).unwrap();
        g.forget_heard();
        g.load_slot(1).unwrap();
        assert!((g.heard.0, g.heard.1) == before);
        assert!(!g.unheard(all[0].0, all[0].1));
        // One from before there were marks for Talk keeps its topics.
        let version = STRIDE + PAYLOAD + 3;
        g.devices.put_save_byte(version, b'1');
        g.load_slot(1).unwrap();
        assert!(g.heard.0 == before.0 && g.heard.1.iter().all(|&h| h == 0));
        g.devices.put_save_byte(version, b'2');
        // A slot that the original wrote has no marks, or those of another game.
        let old = g.devices.save_byte(STRIDE);
        g.devices.put_save_byte(STRIDE, !old);
        g.load_slot(1).unwrap();
        assert!(g.heard.0.iter().all(|&h| h == 0));
    }
}
