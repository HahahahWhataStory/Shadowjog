//! What happens between two pictures: tiles, colors and sprites that the game
//! has put in queues are sent, and the buttons are read. Also waiting for that.
use crate::Game;
use crate::Result;
use crate::SOFT_RESET;
use crate::assets::{Asset, Place};
use crate::devices::picture::Target;
use crate::devices::settings::{Axis, DARK, Setting::*};
use crate::state::tables::*;
use crate::state::{Field, Ref, SCROLL};

enum Wait {
    Frame,
    Tiles(Field),
    Portrait,
    Sprites,
}
impl Game<'_> {
    // Longer drawing operations can cross an interrupt boundary.
    pub(crate) fn drawing_time(&mut self, mut ticks: u64) -> Result {
        if self.instant {
            return Ok(());
        }
        while ticks > 0 {
            self.advance(ticks.min(256));
            ticks = ticks.saturating_sub(256);
            if self.take_interrupt() {
                if !self.devices.fast_work {
                    self.devices.elapse(2)
                }
                self.interrupt()?
            }
            self.present_frame()?
        }
        Ok(())
    }

    /// Whether text should be drawn in no time, and is not yet.
    pub(crate) fn hurry(&self) -> bool {
        !self.instant && self.quick_text()
    }
    pub(crate) fn quick_text(&self) -> bool {
        self.host.settings.instant_text || self.debug.open
    }
    /// Stop the clock while drawing text and windows. Nothing in here may wait
    /// for a frame.
    pub(crate) fn at_once<T>(&mut self, draw: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.instant {
            return draw(self);
        }
        self.devices.freeze(true);
        self.instant = true;
        let result = draw(self);
        self.instant = false;
        self.devices.freeze(false);
        result
    }
    fn take_interrupt(&mut self) -> bool {
        if !self.devices.interrupt_mut().nmi() {
            return false;
        }
        // What it takes to interrupt the game.
        self.devices.elapse(60);
        true
    }
    pub(crate) fn advance(&mut self, cycles: u64) {
        self.devices.elapse(cycles);
        self.devices.sync()
    }

    /// Check the condition as often as the original does. Interrupts can run
    /// between checks, and the window stays responsive without them.
    fn wait_until(&mut self, condition: Wait) -> Result {
        let signal = matches!(condition, Wait::Portrait | Wait::Sprites);
        self.devices.elapse(if signal { 16 } else { 24 });
        let previous = if matches!(condition, Wait::Frame) {
            let frame = self.get(Field::FrameNumber(0));
            self.advance(24);
            frame
        } else {
            0
        };
        let mut polls = 0;
        loop {
            polls += 1;
            if self.take_interrupt() {
                self.devices.sync();
                self.present_frame()?;
                self.interrupt()?;
                polls = 64;
            } else {
                let ready = match condition {
                    Wait::Frame => self.get(Field::FrameNumber(0)) != previous,
                    Wait::Tiles(flag) => self.get(flag) == 0,
                    Wait::Portrait => self.get(Field::PortraitPending(0)) >= 0x8000,
                    Wait::Sprites => self.get(Field::SpritesPending(0)) == 0,
                };
                if signal {
                    self.advance(if ready { 32 } else { 38 });
                    if ready {
                        self.devices.elapse(34)
                    }
                } else {
                    if ready {
                        self.devices.elapse(36)
                    }
                    self.advance(if matches!(condition, Wait::Frame) {
                        42
                    } else {
                        36
                    });
                }
                if ready {
                    self.devices.fast_work = false;
                    return self.present_frame();
                }
            }
            if polls == 64 {
                self.present_frame()?;
                polls = 0;
            }
        }
    }
    pub(crate) fn next_vblank(&mut self) -> Result {
        self.wait_until(Wait::Frame)
    }
    pub(crate) fn wait_tiles(&mut self, flag: Field) -> Result {
        if self.instant {
            while self.get(flag) != 0 {
                self.window_tiles()
            }
            self.devices.fast_work = false;
            return Ok(());
        }
        self.wait_until(Wait::Tiles(flag))
    }
    pub(crate) fn wait_sprites(&mut self) -> Result {
        self.wait_until(Wait::Sprites)
    }
    pub(crate) fn wait_portrait(&mut self) -> Result {
        self.wait_until(Wait::Portrait)
    }

    pub(crate) fn controller_edges(&mut self) -> Result {
        self.devices.elapse(16);
        let held = self.get(Field::Held(0));
        if held == 0x3030 {
            return Err(SOFT_RESET.into());
        }
        let old = self.get(Field::Previous(0));
        self.set(Field::Pressed(0), held & !old);
        self.set(Field::Previous(0), held);
        let invalid = held & 15;
        if invalid != 0 {
            self.set(Field::Held(0), 0);
            self.set(Field::Pressed(0), 0)
        }
        self.devices.fast_work = false;
        self.advance(34 + 162);
        self.present_frame()
    }
    fn draw(&mut self, target: Target, source: Source, size: u16, fill: bool, steps: u64) {
        self.devices.blit(target, source, size, fill, steps);
        if !self.instant {
            self.advance(24)
        }
    }
    fn tiles(&mut self, source: Source, dest: u16, count: u16, stride: u16) {
        self.draw(Target::Tiles(dest, stride), source, count, false, 8)
    }
    fn palette(&mut self, source: Place, dest: u8) {
        self.draw(Target::Palette(dest), Source::Asset(source), 30, false, 7)
    }
    fn background(&mut self, dirty: bool) {
        if self.get(Field::MapBusy(0)) == 0 && dirty {
            self.map_strips()
        }
    }
    /// Send new rows and columns of the map, and the scroll position.
    pub(crate) fn map_strips(&mut self) {
        for (flag, strip, source, step) in [
            (
                Field::ColumnsDirty(0),
                Field::ColumnDest as fn(u32) -> Field,
                MAP_COLUMNS,
                32,
            ),
            (Field::RowsDirty(0), Field::RowDest, MAP_ROWS, 1),
        ] {
            if self.get(flag) != 0 {
                for i in 0..2 {
                    let dest = self.get(strip(2 * i));
                    self.tiles(Source::Table(source.at(64 * i)), dest, 64, step)
                }
                self.set(flag, 0)
            }
        }
        let mut camera = [0; 2];
        for (i, axis) in [Axis::X, Axis::Y].into_iter().enumerate() {
            let value = self.get(SCROLL[i]) >> 2;
            camera[i] = value.into();
            for layer in 0..2 {
                self.devices.set(Scroll(layer, axis), value & 255)
            }
        }
        self.devices.change_map(|m| m.camera = camera)
    }
    pub(crate) fn window_tiles(&mut self) {
        if self.get(Field::ClearTiles(0)) != 0 {
            let size = self.get(Field::ClearSize(0));
            let dest = self.get(Field::ClearDest(0));
            if size > 0x1400 {
                self.set(Field::ClearSize(0), size - 0x1400)
            } else {
                self.set(Field::ClearTiles(0), 0)
            }
            self.set(Field::ClearDest(0), dest.wrapping_add(0xa00));
            self.draw(
                Target::Tiles(dest, 1),
                Source::Asset(Asset::BlankTile.into()),
                size.min(0x1400),
                true,
                8,
            )
        }
        if self.get(Field::SendWindows(0)) != 0 {
            self.tiles(Source::Table(SCREEN), 0x7800, 0x740, 1);
            if self.host.wide() {
                let covered = self.at_once(|g| Ok(g.screen_covered()));
                self.devices.change_map(|m| m.covered = covered == Ok(true))
            }
            self.set(Field::SendWindows(0), 0)
        }
        if self.get(Field::SendLine(0)) != 0 {
            let dest = self.get(Field::LineDest(0));
            let size = self.get(Field::LineSize(0));
            self.tiles(Source::Table(LINE), dest, size, 1);
            self.set(Field::SendLine(0), 0)
        }
        if self.get(Field::FetchTile(0)) != 0 {
            let dest = self.get(Field::LineDest(0));
            self.devices.fetch_glyph(dest, LINE);
            if !self.instant {
                self.advance(24)
            }
            self.set(Field::FetchTile(0), 0)
        }
    }
    fn colors(&mut self) {
        if self.get(Field::ColorsPending(0)) != 0 {
            let n = self.get(Field::ColorCount(0));
            if n > 0 {
                for i in (1..=n).rev() {
                    let palette = self.get(Field::MapPalette(i as u32 * 2));
                    self.palette(Asset::MapPalettes + (palette << 5), ((i << 4) + 1) as u8)
                }
                let backdrop = self.get(Field::Backdrop(0));
                self.devices.graphics_cost(3);
                crate::devices::video::colors(&mut self.devices, 0, &backdrop.to_le_bytes());
                self.set(Field::ColorsPending(0), 0)
            }
        }
        let source = self.get(Field::CycleUpload(0));
        if source != 0 {
            let index = self.get(Field::CycleIndex(0)) as u32;
            let color = self.low(Field::CycleColor(index));
            let size = self.get(Field::CycleSize(0));
            self.draw(
                Target::Palette(color),
                Source::Asset(Asset::ColorData + source as u32),
                size,
                false,
                9,
            );
            self.set(Field::CycleUpload(0), 0)
        }
    }
    fn sprites(&mut self) {
        let n = self.get(Field::PaletteCount(0));
        for i in (0..n as u32).step_by(2).rev() {
            let colors = Asset::ActorPalettes + (self.get(Field::PaletteQueue(i)) << 4);
            self.palette(colors, 0x81u8.wrapping_add((i << 3) as u8))
        }
        let mut i = self.get(Field::SpriteTail(0));
        while i < 0x8000 {
            let addr = i as u32;
            let source = self.get(Field::SpriteSource(addr));
            let dest = self.get(Field::SpriteDest(addr));
            let bank = self.low(Field::SpriteBank(addr));

            let source = Source::Asset(Place::linked(bank, source));
            self.draw(Target::Tiles(dest, 1), source, 64, false, 9);
            i = i.wrapping_sub(2)
        }
        self.set(Field::SpriteTail(0), i);
        self.draw(Target::Sprites, Source::Table(SPRITES), 544, false, 7);
        let beside = self.beside.clone();
        self.devices.change_map(|m| m.sprites = beside);
        self.set(Field::SpritesPending(0), 0)
    }
    fn portrait_tiles(&mut self) {
        let dest = self.get(Field::PortraitPending(0));
        if dest >= 0x8000 {
            return;
        }
        self.draw(
            Target::Tiles(dest, 1),
            Source::Table(PORTRAIT),
            4096,
            false,
            3,
        );
        let colors = self.place(Ref::Portrait) + 3;
        let first = self.low(Field::PortraitColor(0));
        self.palette(colors, first);
        self.set(Field::PortraitPending(0), 0xffff)
    }
    fn pointer(&mut self) {
        self.host.mouse.sides = self.host.wide() && self.devices.sides_visible();
        let kind = self.get(Field::PointerUpload(0));
        if kind != 0 {
            let src = match kind {
                0xfffe => Asset::HandTiles,
                0xfffd => Asset::SpellTiles,
                _ => Asset::AimTiles,
            };
            for dest in [0, 0x100] {
                let offset = if dest == 0 { 0 } else { 64 };
                self.draw(
                    Target::Tiles(dest, 1),
                    Source::Asset(src + offset),
                    64,
                    false,
                    if dest == 0 { 11 } else { 5 },
                )
            }
            self.set(Field::PointerUpload(0), 0)
        }
        let x = self.high(Field::PointerPosition(0));
        let shown = self.get(Field::PointerShape(0)) != 0;
        let y = if shown {
            self.high(Field::PointerPosition(2))
        } else {
            240
        };
        self.devices.graphics_cost(if shown { 6 } else { 4 });
        let cursor = [x, y, 0, 0x30];
        self.devices
            .upload(Target::Pointer, &cursor[..if shown { 4 } else { 2 }]);
        if shown && self.host.mouse.sides {
            // Read off the clock, which must not depend on the port.
            if let Ok(x) = self.at_once(|g| Ok(g.pointer_x())) {
                self.devices.place_pointer(x >> 8)
            }
        }
    }
    fn brightness(&mut self) {
        let rate = self.get(Field::FadeStep(0)) as i16;
        if rate == 0 {
            return;
        }
        let left = self.get(Field::FadeWait(0)).wrapping_sub(1);
        self.set(Field::FadeWait(0), left);
        if left != 0 {
            return;
        }
        self.set(Field::FadeWait(0), rate.unsigned_abs());
        let value = self.low(Field::Brightness(0));
        if value & 15 == if rate < 0 { 0 } else { 15 } {
            self.set(Field::FadeStep(0), 0)
        } else {
            self.set_low(
                Field::Brightness(0),
                if rate < 0 {
                    value - 1
                } else {
                    (value + 1) & 127
                },
            )
        }
    }
    pub(crate) fn vblank(&mut self) -> Result {
        self.advance(680);
        self.devices.set(Brightness, DARK);
        let dirty = self.get(Field::SpritesPending(0)) != 0;
        self.background(dirty);
        self.window_tiles();
        self.colors();
        if dirty {
            self.sprites()
        }
        self.update_scene_effect()?;
        self.portrait_tiles();
        self.advance(1100);
        self.stage_buttons();
        self.pointer();
        self.brightness();
        for (p, setting) in [
            (Field::Brightness(0), Brightness),
            (Field::MainLayers(0), MainLayers),
            (Field::SubLayers(0), SubLayers),
            (Field::MaskedLayers(0), MaskedMain),
        ] {
            let value = self.low(p);
            self.devices.set(setting, value.into())
        }
        let channels = self.low(Field::LineChannels(0));
        self.devices.set_line_channels(channels);
        self.devices.elapse(44); // interrupt return
        self.advance(960);
        Ok(())
    }
}
