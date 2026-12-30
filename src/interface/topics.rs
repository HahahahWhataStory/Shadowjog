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
const MAGIC: [u8; 4] = *b"SJT1";
const MARKS: usize = PAYLOAD + MAGIC.len() + 2;
const SIZE: usize = 40;
const _: () = assert!(MARKS + SIZE <= STRIDE);

/// A bit for each keyword, by conversation.
pub(crate) struct Heard([u64; CONVERSATIONS]);
impl Default for Heard {
    fn default() -> Self {
        Self([0; CONVERSATIONS])
    }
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
        if topic < 64
            && let Some(heard) = self.heard.0.get_mut(id as usize)
        {
            *heard |= 1 << topic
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
        let bytes = MAGIC.into_iter().chain(checksum).chain(marks);
        for (i, b) in bytes.enumerate() {
            self.devices.put_save_byte(slot * STRIDE + PAYLOAD + i, b)
        }
    }
    pub(crate) fn load_heard(&mut self, slot: usize) {
        self.forget_heard();
        let start = slot * STRIDE;
        let checksum = [0, 1].map(|i| self.devices.save_byte(start + i));
        let expected = MAGIC.into_iter().chain(checksum);
        for (i, b) in expected.enumerate() {
            if self.devices.save_byte(start + PAYLOAD + i) != b {
                return;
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
        let before = g.heard.0;
        g.store_slot(1).unwrap();
        g.store_slot(0).unwrap();
        g.forget_heard();
        g.load_slot(1).unwrap();
        assert!(g.heard.0 == before);
        assert!(!g.unheard(all[0].0, all[0].1));
        // A slot that the original wrote has no marks, or those of another game.
        let old = g.devices.save_byte(STRIDE);
        g.devices.put_save_byte(STRIDE, !old);
        g.load_slot(1).unwrap();
        assert!(g.heard.0.iter().all(|&h| h == 0));
    }
}
