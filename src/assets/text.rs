//! Compressed text dictionaries and catalogue lookup.
use crate::assets::{Asset, Assets};
/// The longest text a script or mod may supply.
pub const LONGEST: usize = 255;

/// Tables of text IDs: start and distance between entries.
pub const MESSAGES: (Asset, usize, u16) = (Asset::Messages, 2, 0x264);
pub const KEYWORDS: (Asset, usize, u16) = (Asset::Keywords, 2, 64);
pub const TYPES: (Asset, usize, u16) = (Asset::Kinds, 6, 0x113);
pub const MEMBERS: (Asset, usize, u16) = (Asset::MemberNames, 2, 13);

pub fn id(rom: Assets, (base, step, count): (Asset, usize, u16), i: u16) -> Option<u16> {
    (i < count).then(|| rom.u16(base + i as usize * step))
}

/// Huffman codes for pairs of characters.
pub fn decode(rom: Assets, id: u16) -> Vec<u8> {
    decode_stream(rom, id).0
}
/// Also returns how many bytes of code it took, and the bits left of the last.
pub(crate) fn decode_stream(rom: Assets, id: u16) -> (Vec<u8>, u64, u64) {
    let half = if id < 0x8000 {
        Asset::TextsLow
    } else {
        Asset::TextsHigh
    };
    let mut p = half + (id | 0x8000);
    let (mut bits, mut left) = (0, 0);
    let mut bytes = 0;
    let mut out = vec![];
    while out.len() < 2000 {
        let mut node = 0;
        let pair = loop {
            if left == 0 {
                bits = u16::from_be_bytes([rom.at(p)[0], rom.at(p + 1)[0]]);
                left = 16;
                p += 2;
                bytes += 2;
            }
            left -= 1;
            let next = rom.u16(Asset::TextTree + node + 2 * (bits >> left & 1) as usize);
            if next >= 0x8000 {
                break next;
            }
            node = next as usize;
        };
        for c in [(pair >> 8 & 127) as u8, (pair & 127) as u8] {
            match c {
                10 => return (out, bytes, left),
                0 => {}
                _ => out.push(c),
            }
        }
    }
    (out, bytes, left)
}
