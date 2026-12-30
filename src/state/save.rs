//! Two slots and four shared settings bytes, in the format of the original.
//! State::exchange lists what a slot holds, in order.
use crate::Game;
use crate::Result;
use crate::assets::word;
use crate::state::{Attribute, Field};

pub const SIZE: usize = 8192;
pub const STRIDE: usize = 0xffe;
pub const SETTINGS: usize = 2 * STRIDE;
pub(crate) const PAYLOAD: usize = 0xf04;

/// The image of a slot, which is written or read from start to end.
pub(crate) struct Slot {
    image: [u8; PAYLOAD],
    at: usize,
    load: bool,
}
impl Slot {
    pub(crate) fn empty() -> Self {
        Self {
            image: [0; PAYLOAD],
            at: 0,
            load: false,
        }
    }
    pub(crate) fn load(image: &[u8; PAYLOAD]) -> Self {
        Self {
            image: *image,
            at: 0,
            load: true,
        }
    }
    pub(crate) fn byte(&mut self, v: &mut u8) {
        let saved = &mut self.image[self.at];
        if self.load {
            *v = *saved
        } else {
            *saved = *v
        }
        self.at += 1
    }
    pub(crate) fn word(&mut self, v: &mut u16) {
        let mut bytes = v.to_le_bytes();
        bytes.iter_mut().for_each(|b| self.byte(b));
        *v = u16::from_le_bytes(bytes)
    }
    /// An attribute, given by its place in `Attribute::ALL`.
    pub(crate) fn attribute(&mut self, index: &mut u16) {
        let mut saved = Attribute::saved(*index);
        self.word(&mut saved);
        *index = Attribute::index_of(saved).unwrap_or(0) as u16
    }
    pub(crate) fn image(self) -> [u8; PAYLOAD] {
        assert_eq!(self.at, PAYLOAD);
        self.image
    }
}

// Each carry goes back into the low byte, and 255 counts as zero.
pub(crate) fn valid_slot(data: &[u8]) -> bool {
    data.len() >= PAYLOAD && word(data, 0) == slot_checksum(data)
}
fn slot_checksum(data: &[u8]) -> u16 {
    let add = |a: u8, b: u8| ((a as u16 + b as u16) % 255) as u8;
    let (mut lo, mut hi) = (0, 0xad);
    for &byte in &data[2..PAYLOAD] {
        lo = add(lo, byte);
        hi = add(hi, lo)
    }
    let low = !add(lo, hi);
    let high = !add(low, lo);
    u16::from_le_bytes([low, high]) ^ 0xabe6
}
impl Game<'_> {
    /// The title menu checks the slot before choosing it.
    pub(crate) fn load_slot(&mut self, slot: usize) -> Result<u16> {
        if slot >= 2 {
            return Err(format!("invalid save slot {slot}"));
        }
        let image = std::array::from_fn(|i| self.devices.save_byte(slot * STRIDE + i));
        self.devices.load_image(&image);
        self.load_heard(slot);
        Ok(self.get(Field::Scene(0)))
    }
    // The settings at the end stay as they are. The padding has the topics heard.
    pub(crate) fn store_slot(&mut self, slot: u16) -> crate::Result {
        if slot > 1 {
            return Err(format!("invalid save slot {slot}"));
        }

        let mut data = self.devices.save_image();
        let checksum = slot_checksum(&data);
        data[..2].copy_from_slice(&checksum.to_le_bytes());
        let addr = slot as usize * STRIDE;
        for (i, b) in data.into_iter().enumerate() {
            self.devices.put_save_byte(addr + i, b)
        }
        self.store_heard(slot as usize, checksum.to_le_bytes());
        self.devices.sync();
        Ok(())
    }
}
