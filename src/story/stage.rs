//! What the Matrix and the travel films share: clearing the picture, reading a
//! list of set-up commands, waiting for frames and fading.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::devices::picture::Target;
use crate::devices::settings::{Axis, DARK, Port, Setting, Setting::*};
use crate::state::tables::*;
use crate::state::{Byte, Field};

/// What happens at the start of every vertical blank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Handler {
    Gameplay,
    Matrix,
    Film,
    Ending,
    Blank,
}
impl Handler {
    /// The handler that a set-up list names.
    fn decode(number: u16) -> Result<Self> {
        match number {
            1 => Ok(Self::Matrix),
            2 => Ok(Self::Film),
            3 => Ok(Self::Ending),
            // The city's own. The ending replaces it before the first frame.
            4 => Ok(Self::Blank),
            _ => Err(format!("unknown interrupt handler {number}")),
        }
    }
}

impl Game<'_> {
    pub(crate) fn settings(&mut self, values: &[(Setting, u16)]) {
        for &(setting, v) in values {
            self.devices.set(setting, v);
        }
    }
    pub(crate) fn set_handler(&mut self, handler: Handler) {
        self.devices.state().handler = handler;
        self.devices.elapse(24)
    }
    /// Run the interrupt handler the game has chosen.
    pub(crate) fn interrupt(&mut self) -> Result {
        self.devices.elapse(24);
        let handler = self.devices.state().handler;
        self.devices.setting_time(1);
        self.devices.elapse(32);
        let frame = self.get(Field::FrameNumber(0)).wrapping_add(1);
        self.set(Field::FrameNumber(0), frame);
        if matches!(handler, Handler::Gameplay) {
            return self.vblank();
        }
        self.stage_time(500);
        self.devices.elapse(24); // second callback lookup
        match handler {
            Handler::Matrix => self.matrix_vblank(),
            Handler::Film => self.film_vblank(),
            Handler::Ending => self.ending_vblank(),
            Handler::Blank => {}
            Handler::Gameplay => unreachable!(),
        }
        self.devices.elapse(44); // interrupt return
        self.stage_time(400);
        Ok(())
    }
    /// Time spent inside an interrupt, where another one cannot begin.
    pub(crate) fn stage_time(&mut self, clocks: u64) {
        self.advance(clocks)
    }
    /// Read the controller once it has been polled.
    pub(crate) fn stage_buttons(&mut self) {
        while self.devices.buttons_busy() {
            self.stage_time(48)
        }
        let buttons = self.devices.sampled_buttons();
        self.set(Field::Held(0), buttons)
    }

    /// Turn the picture off and clear the settings, tiles and sprites.
    pub(crate) fn clear_stage(&mut self) -> Result {
        let hw = &mut self.devices;
        hw.show_map(None);
        self.set_byte(Byte::InterruptMode, 1);
        self.devices.frame_events(false, true);
        self.settings(&[(Brightness, DARK)]);
        self.devices.frame_events(false, true);
        self.set_handler(Handler::Blank);
        self.settings(&[(SpriteTiles, 0), (Mode, 0)]);
        for i in 0..2 {
            self.settings(&[(LayerTiles(i), 0), (WindowLogic(i), 0)])
        }
        for i in 0..4 {
            self.settings(&[
                (LayerMap(i), 0),
                (Scroll(i, Axis::X), 0),
                (Scroll(i, Axis::Y), 0),
                (WindowEdge(i), 0),
            ])
        }
        for i in 0..3 {
            self.settings(&[(Windows(i), 0)])
        }
        self.settings(&[
            (MainLayers, 0),
            (SubLayers, 0),
            (MaskedMain, 0),
            (MaskedSub, 0),
            (BlendMode, 0),
            (BlendColor, 0xe0),
            (BlendSource, 0x30),
        ]);
        let hw = &mut self.devices;
        hw.set_line_channels(0);
        hw.frame_events(false, false);
        hw.enable_fast_assets();
        // The original clears more settings than it uses.
        hw.setting_time(36);
        self.fill_tiles(0, 0, Asset::Zero)?;
        self.hide_sprites(0);
        for i in (0..32).step_by(2) {
            STAGE_SPRITES_HIGH.set_word(self, i, 0)
        }
        self.send_sprites();
        let color = self.get(Field::FreeSprites(0)).to_le_bytes();
        crate::devices::video::colors(&mut self.devices, 0x10, &color.repeat(256));
        self.stage_time(256 * 28 + 6 - 16);
        self.set(Field::FreeSprites(0), 0);
        self.devices.elapse(16);
        self.drawing_time(20000)
    }
    /// Fill video memory with one byte. A size of zero means all of it.
    pub(crate) fn fill_tiles(&mut self, dest: u16, size: u16, byte: Asset) -> Result {
        self.devices.blit(
            Target::Tiles(dest, 1),
            Source::Asset(byte.into()),
            size,
            true,
            11,
        );
        self.devices.sync();
        self.drawing_time(200)
    }
    /// Move the sprites from an offset on below the picture.
    pub(crate) fn hide_sprites(&mut self, from: u32) {
        for i in (from..0x200).step_by(4) {
            STAGE_SPRITES.set_word(self, i, 0xf0ff);
            // Scrolling on certain lines fails if more than a line passes at once.
            if i % 64 == 0 {
                self.devices.sync()
            }
        }
    }
    pub(crate) fn send_sprites(&mut self) {
        self.devices.blit(
            Target::Sprites,
            Source::Table(STAGE_SPRITES),
            544,
            false,
            10,
        );
        self.devices.sync()
    }
    /// The original keeps the sprites of the Matrix and the films in the place
    /// of the actors. An actor that has no pose yet turns more slowly if it
    /// finds a small number there.
    pub(crate) fn leave_stage(&mut self) {
        let state = self.devices.state();
        for i in 0..16 {
            let [low, high] = [0, 1].map(|k| state.tables.byte(STAGE_SPRITES_HIGH, 2 * i + k));
            let left = u16::from_le_bytes([low, high]);
            state.fields.actors[27 + i as usize].repeat = left
        }
    }
    /// Commands with their arguments, ending in zero.
    pub(crate) fn set_stage(&mut self, list: impl Into<Place>) -> Result {
        let mut p = list.into();
        let mut inline_color = 0u8;
        let mut low = None;
        loop {
            let command = self.data8(p);
            let words = [1, 3, 5, 7].map(|i| self.data16(p + i));
            self.drawing_time(200)?;
            p += 1 + match command {
                0 => return Ok(()),
                1 => 0,
                // The interrupt handler.
                2 => {
                    self.set_handler(Handler::decode(words[0])?);
                    self.devices.elapse(8);
                    4
                }
                // Packed tiles: destination, source and size.
                3 => {
                    let [dest, low, bank, size] = words;
                    let block = Place::linked(bank as u8, low);
                    self.unpack(block, STAGE_TILES, None)?;
                    self.devices
                        .queue_tiles(dest, Source::Table(STAGE_TILES), size);
                    self.devices.sync();
                    8
                }
                // Colors: number, first, source.
                4 => {
                    let [range, bank, low, _] = words;
                    let source = Place::linked(bank as u8, low);
                    self.stage_colors(range as u8, (range >> 8) as u8, source)?;
                    6
                }
                // A setting and its value.
                5 if matches!(Port::decode(words[0]), Some(Port::ColorNumber)) => {
                    inline_color = words[1] as u8;
                    low = None;
                    self.devices.graphics_cost(1);
                    3
                }
                5 if matches!(Port::decode(words[0]), Some(Port::Color)) => {
                    let byte = words[1] as u8;
                    if let Some(first) = low.take() {
                        crate::devices::video::colors(
                            &mut self.devices,
                            inline_color,
                            &[first, byte],
                        );
                        inline_color = inline_color.wrapping_add(1)
                    } else {
                        low = Some(byte)
                    }
                    self.devices.graphics_cost(1);
                    3
                }
                5 => {
                    let Some(Port::Setting(setting)) = Port::decode(words[0]) else {
                        return Err(format!("unknown setting {} at {p:?}", words[0]));
                    };
                    self.settings(&[(setting, words[1] & 255)]);
                    3
                }
                6..=8 => 0,
                _ => return Err(format!("unknown set-up command {command} at {p:?}")),
            }
        }
    }
    fn stage_colors(&mut self, count: u8, first: u8, source: Place) -> Result {
        self.devices.graphics_cost(1);
        let mut palette = vec![];
        for i in 0..2 * count as u32 {
            let v = self.data8(source + i);
            STAGE_COLORS.set(self, 2 * first as u32 + i, v);
            palette.push(v);
            self.devices.graphics_cost(1)
        }
        crate::devices::video::colors(&mut self.devices, first, &palette);
        self.drawing_time(60 * count as u64)
    }
    pub(crate) fn start_interrupts(&mut self) {
        let v = self.byte(Byte::InterruptMode) | 0x81;
        self.set_byte(Byte::InterruptMode, v);
        self.devices.frame_events(v & 128 != 0, v & 1 != 0)
    }
    pub(crate) fn stop_interrupts(&mut self) {
        let v = self.byte(Byte::InterruptMode) & 0x7f;
        self.set_byte(Byte::InterruptMode, v);
        self.devices.frame_events(v & 128 != 0, v & 1 != 0)
    }
    /// Wait for the next frame.
    pub(crate) fn stage_frame(&mut self) -> Result {
        if self.byte(Byte::InterruptMode) < 0x80 {
            while self.devices.between_pictures() {
                self.drawing_time(20)?
            }
            return Ok(());
        }
        let frame = self.low(Field::FrameNumber(0));
        while self.low(Field::FrameNumber(0)) == frame {
            self.drawing_time(28)?;
        }
        Ok(())
    }
    pub(crate) fn fade_stage(&mut self, inward: bool) -> Result {
        for i in 0..16 {
            self.stage_frame()?;
            self.settings(&[(Brightness, if inward { i } else { 15 - i })])
        }
        if !inward {
            self.settings(&[(Brightness, DARK)])
        }
        Ok(())
    }
}
