//! Portraits of conversations and the character screen. They are unpacked,
//! sent as sprites, and uncovered from the middle by a color window.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::state::tables::*;
use crate::state::{Field, Ref};

/// Lines the window is open for: the table, its source and size.
const CONVERSATION: (Buffer, Asset, u32) = (TALK_WINDOW, Asset::ConversationWindow, 16);
const CHARACTER: (Buffer, Asset, u32) = (CHARACTER_WINDOW, Asset::CharacterWindow, 13);

impl Game<'_> {
    pub(crate) fn unpack_portrait(&mut self, record: Place) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.unpack_portrait(record));
        }
        let picture = self.rom.follow(record);
        self.set_place(Ref::Portrait, picture);
        let block = self.rom.follow(picture);
        self.unpack(block, PORTRAIT, None)?;
        // Rows of 8 tiles become rows of 16.
        for row in (1..8).rev() {
            for i in (0..256).rev() {
                let v = PORTRAIT.get(self, 256 * row + i);
                PORTRAIT.set(self, 512 * row + i, v)
            }
            self.drawing_time(9200)?
        }
        Ok(())
    }
    /// Send the picture to one half of the sprite tiles.
    fn send_portrait(&mut self, tiles: u16) -> Result {
        // Keep the normal order of the cycling color and the portrait.
        while self.quick_text() && self.get(Field::CycleUpload(0)) != 0 {
            self.next_vblank()?
        }
        self.set(
            Field::PortraitColor(0),
            if tiles == 0 { 0x91 } else { 0xa1 },
        );
        self.devices.graphics_cost(8);
        self.set(Field::PortraitPending(0), tiles);
        self.wait_portrait()
    }
    /// Show the picture on the left, without other sprites.
    pub(crate) fn left_portrait(&mut self) -> Result {
        self.send_portrait(0)?;
        self.beside.clear();
        for i in (1..512).step_by(4).rev() {
            SPRITES.set(self, i, 0xf0)
        }
        for i in (0..32).step_by(2) {
            SPRITES_HIGH.set_word(self, i, 0)
        }
        SPRITES.set_word(self, 4, 0x83a6);
        SPRITES.set_word(self, 6, 0x3200);
        self.drawing_time(4500)
    }
    pub(crate) fn right_portrait(&mut self, mirrored: bool) -> Result {
        self.send_portrait(0x800)?;
        SPRITES.set_word(self, 8, 0x1a1a);
        SPRITES.set_word(self, 10, if mirrored { 0x7480 } else { 0x3480 });
        SPRITES_HIGH.set_word(self, 0, 0x28);
        self.submit_sprites();
        Ok(())
    }
    pub(crate) fn submit_sprites(&mut self) {
        let ready = self.get(Field::SpritesPending(0));
        self.set(Field::SpritesPending(0), ready.wrapping_add(1))
    }
    pub(crate) fn character_portrait(&mut self) -> Result {
        let id = self.get(Field::Portrait(0));
        self.devices.set_sprite_tiles(0x40);
        self.set(Field::PaletteCount(0), 0);
        self.unpack_portrait(crate::interface::dialogue::record(self, id))?;
        self.left_portrait()?;
        self.right_portrait(false)?;
        self.start_uncovering(CHARACTER)?;
        for x in self.opening() {
            self.next_vblank()?;
            CHARACTER_WINDOW.set(self, 5, x + 0x39);
            CHARACTER_WINDOW.set(self, 4, 0x3a - x)
        }
        Ok(())
    }
    /// How far the window is open in each frame. Only the end if in a hurry.
    fn opening(&self) -> std::iter::StepBy<std::ops::Range<u8>> {
        let first = if self.quick_text() { 32 } else { 2 };
        (first..0x21).step_by(3)
    }
    pub(crate) fn uncover_portraits(&mut self) -> Result {
        self.start_uncovering(CONVERSATION)?;
        for x in self.opening() {
            self.next_vblank()?;
            self.open_to(x)
        }
        Ok(())
    }
    pub(crate) fn cover_portraits(&mut self) -> Result {
        let last = if self.quick_text() { 2 } else { 0x20 };
        for x in (1..last).step_by(3).rev() {
            self.next_vblank()?;
            self.open_to(x)
        }
        self.set(Field::MaskedLayers(0), 0);
        let channels = self.low(Field::LineChannels(0));
        self.set_low(Field::LineChannels(0), channels & !1);
        Ok(())
    }
    /// The window's edges around both portraits.
    fn open_to(&mut self, x: u8) {
        for (p, v) in [(5, x + 0x39), (11, x + 0xc5), (4, 0x3a - x), (10, 0xc6 - x)] {
            TALK_WINDOW.set(self, p, v)
        }
    }
    fn start_uncovering(&mut self, (table, source, size): (Buffer, Asset, u32)) -> Result {
        self.devices.begin_window_mask(table);
        for i in (0..size).rev() {
            let v = self.data8(source + i);
            table.set(self, i, v)
        }

        let channels = self.low(Field::LineChannels(0));
        self.set_low(Field::LineChannels(0), channels | 1);
        self.set(Field::MaskedLayers(0), 15);
        self.drawing_time(600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Settings;

    /// A cycling color can wait to be sent when a menu opens at once. It must
    /// survive the pending portrait.
    #[test]
    #[ignore = "needs ROM assets"]
    fn portraits_leave_other_colors_alone() {
        let mut g = crate::test_game(usize::MAX);
        g.host.settings = Settings {
            instant_text: true,
            ..Default::default()
        };
        g.init_engine().unwrap();
        g.set_low(Field::Brightness(0), 15);
        let palette = |g: &mut Game| {
            (0..3).for_each(|_| g.next_vblank().unwrap());
            g.devices.picture().colors
        };
        let before = palette(&mut g);
        g.set(Field::CycleSize(0), 8);
        g.set(Field::CycleColor(0), 0x40);
        g.set(Field::CycleIndex(0), 0);
        g.set(Field::CycleUpload(0), 0xfe00);
        g.set(Field::Portrait(0), 75);
        g.character_portrait().unwrap();
        let after = palette(&mut g);
        let changed: Vec<_> = (0..256).filter(|&i| before[i] != after[i]).collect();
        // The four colors that cycle, and the two palettes of the portraits.
        let expected = |i: &usize| matches!(i, 0x40..=0x43 | 0x91..=0x9f | 0xa1..=0xaf);
        assert!(changed.iter().all(expected), "{changed:02X?}");
        assert!(changed.iter().any(|i| *i > 0xa0))
    }
}
