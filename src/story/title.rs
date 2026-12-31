//! The title screen and its menus: new game, saved games and options.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::assets::{Assets, word};
use crate::devices::Devices;
use crate::devices::settings::{DARK, Setting::*};
use crate::devices::video::*;
use crate::state::save::{SETTINGS, STRIDE, valid_slot};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Choice {
    New,
    Slot(usize),
    Demo,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Page {
    Main,
    Saves,
    Options,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    stereo: u8,
    controls: u8,
    music: u8,
}
impl Settings {
    fn check(self) -> u8 {
        let mut value = 0xeb_u16;
        for byte in [self.music, self.controls, self.stereo] {
            value = (value & 255) + (value >> 8) + byte as u16;
        }
        value as u8 ^ 0x5a
    }
    fn toggle(&mut self, row: usize) {
        match row {
            0 => self.controls ^= 1,
            1 => self.stereo ^= 128,
            2 => {
                self.music = match self.music {
                    3 => 1,
                    1 => 0,
                    _ => 3,
                }
            }
            _ => unreachable!(),
        }
    }
    fn labels(self) -> [Option<Asset>; 5] {
        [
            Some(if self.controls == 1 {
                Asset::TitleControlsOne
            } else {
                Asset::TitleControlsTwo
            }),
            Some(if self.stereo != 0 {
                Asset::TitleStereo
            } else {
                Asset::TitleMono
            }),
            Some(match self.music {
                0 => Asset::TitleSoundNone,
                1 => Asset::TitleSoundEffects,
                _ => Asset::TitleSoundAll,
            }),
            None, // Port options use a local label.
            Some(Asset::TitleOptionsExit),
        ]
    }
}
fn move_row(row: usize, up: bool, disabled: &[bool]) -> usize {
    let count = disabled.len();
    let delta = if up { count - 1 } else { 1 };
    (1..=count)
        .map(|n| (row + n * delta) % count)
        .find(|&r| !disabled[r])
        .expect("Exit is always enabled")
}
struct Title {
    map: [u8; 2048],
    palette: [u8; 128],
    font: Vec<u8>,
    objects: [u8; 544],
    small: Vec<u8>,
    large: Vec<u8>,
    counters: [usize; 4],
    ticks: u16,
    random: [u16; 2],
}
impl Title {
    fn new(rom: Assets) -> Self {
        let mut palette = [255; 128];
        palette[..32].copy_from_slice(&rom.at(Asset::MenuColors)[..32]);
        let mut title = Self {
            map: [0; 2048],
            palette,
            font: rom.unpack(Asset::IntroductionFont),
            objects: hidden(),
            small: rom.unpack(Asset::SmallLetters),
            large: rom.unpack(Asset::LargeLetters),
            counters: [0; 4],
            ticks: 0,
            random: [0; 2],
        };
        title.clear(rom);
        title
    }
    fn text(&mut self, offset: usize, label: &[u8], xor: u16) {
        for (i, &c) in label.iter().enumerate() {
            let tile = (word(&self.font, 2 * (c as usize - 32)) | 0x2400) ^ xor;
            let pos = offset + i * 2;
            self.map[pos..pos + 2].copy_from_slice(&tile.to_le_bytes())
        }
    }
    fn clear(&mut self, rom: Assets) {
        for cell in self.map.chunks_exact_mut(2) {
            cell.copy_from_slice(&0x2400u16.to_le_bytes())
        }
        self.text(0x684, rom.text(Asset::TitleText), 0);
    }
    fn draw(&mut self, rom: Assets, labels: &[Option<Asset>], disabled: &[bool], row: usize) {
        self.clear(rom);
        for (i, &label) in labels.iter().enumerate() {
            self.text(
                0x414 + 128 * i,
                label.map_or(b"PORT OPTIONS", |label| rom.text(label)),
                if disabled[i] { 0x400 } else { 0 },
            );
        }
        self.text(0x410 + row * 128, b"#", 0)
    }
    fn shade(&mut self, rom: Assets, index: usize) {
        let shift = rom.u16(Asset::FadeShifts + index);
        let mask = rom.u16(Asset::FadeMasks + index);
        for i in (0..96).step_by(2) {
            let c = (((rom.u16(Asset::TitleColors + i) ^ 0x7fff) & mask) >> shift) ^ 0x7fff;
            self.palette[32 + i..34 + i].copy_from_slice(&c.to_le_bytes())
        }
    }
    // Four independent animation counters choose ten tile strips.
    fn animate(&mut self, hw: &mut Devices, rom: Assets) -> Option<u16> {
        if self.ticks == 0 {
            return None;
        }
        for i in 0..10 {
            let group = match i {
                0 | 1 => i,
                2..=5 => 2,
                _ => 3,
            };
            let frame = self.counters[group] + (group & 1) * 24;
            let (src, offset) = if i < 2 {
                (&self.small, frame * 128)
            } else {
                (
                    &self.large,
                    (frame / 8) * 4096 + (frame % 8) * 128 + ((i - 2) % 4) * 1024,
                )
            };
            tiles(
                hw,
                rom.u16(Asset::GlowTiles + i * 2),
                &src[offset..offset + 128],
            );
        }
        if self.ticks & 7 == 0 {
            for x in &mut self.counters {
                *x = (*x + 1).min(23)
            }
        }
        self.ticks = self.ticks.wrapping_add(1);
        let i = ((self.roll() & 6) / 2) as usize;
        if self.counters[i] == 23 && self.roll() & 2047 < 30 {
            self.counters[i] = 0;
            return Some(rom.u16(Asset::GlowSounds + 2 * i));
        }
        None
    }
    fn roll(&mut self) -> u16 {
        let (a, c) = (self.random[0] ^ self.random[1] ^ self.ticks).overflowing_add(0xadb);
        self.random = [a, (a << 1) | c as u16];
        self.random[1]
    }
}
impl Game<'_> {
    fn menu_settings(&mut self) -> Settings {
        let hw = &mut self.devices;
        Settings {
            stereo: hw.save_byte(SETTINGS) & 128,
            controls: hw.save_byte(SETTINGS + 1) & 1,
            music: hw.save_byte(SETTINGS + 2),
        }
    }
    fn save_settings(&mut self, s: Settings) {
        for (i, v) in [s.stereo, s.controls, s.music, s.check()]
            .into_iter()
            .enumerate()
        {
            self.devices.put_save_byte(SETTINGS + i, v)
        }
    }
    pub fn restore_settings(&mut self) -> Result {
        let mut s = self.menu_settings();
        if s.check() != self.devices.save_byte(SETTINGS + 3) {
            s = Settings {
                stereo: 128,
                controls: 0,
                music: 3,
            }
        }
        self.save_settings(s);
        Ok(())
    }
    pub fn apply_sound(&mut self) -> Result {
        let s = self.menu_settings();
        self.command(20, u16::from_le_bytes([s.stereo, s.controls]))
    }
    fn title_frame(&mut self, t: &mut Title) -> Result {
        let hw = &mut self.devices;
        sprites(hw, &t.objects);
        tiles(hw, 0x800, &t.map);
        colors(hw, 0, &t.palette);
        if let Some(sound) = t.animate(hw, self.rom) {
            self.command(15, 14)?;
            self.command(7, sound)?;
            self.command(15, 1)?
        }
        self.frame()
    }
    fn reveal(&mut self, t: &mut Title) -> Result {
        self.wait_port(2, 2)?;
        for b in 0..16 {
            set(&mut self.devices, Brightness, b);
            self.title_frame(t)?
        }
        self.wait_port(2, 3)?;
        let base = word(&t.palette, 16);
        let mut color = base;
        for i in (0..16).step_by(2).rev() {
            self.title_frame(t)?;
            self.title_frame(t)?;
            if i < 10 {
                t.palette[22 + i..24 + i].copy_from_slice(&base.to_le_bytes())
            }
            color = color.wrapping_add(0x863);
            t.palette[16 + i..18 + i].copy_from_slice(&color.to_le_bytes());
        }
        for i in 0..12 {
            self.title_frame(t)?;
            t.shade(self.rom, i & !1);
            if i >= 6 {
                let pos = 14 + (((i - 6) & !1) ^ 6);
                t.palette[pos..pos + 2].copy_from_slice(&base.to_le_bytes())
            }
            set(&mut self.devices, MainLayers, 7);
        }
        self.title_frame(t)?;
        t.objects[..16].copy_from_slice(&self.rom.at(Asset::TitleSprites)[..16]);
        t.objects[512] = 0xaa;
        self.command(7, self.rom.u16(Asset::RevealSound))?;
        self.command(7, self.rom.u16(Asset::RevealMusic))?;
        set(&mut self.devices, SpriteTiles, 0x23);
        set(&mut self.devices, MainLayers, 0x17);
        t.ticks = 1;
        Ok(())
    }
    pub fn title(&mut self, short: bool) -> Result<Choice> {
        self.host.title_menu = true;
        self.host.sides(crate::render::renderer::Sides::Title);
        self.mark("Title");
        let start = self.host.frame;
        self.command(2, 0x7f7f)?;
        self.request(2, 0)?;
        self.prepare(Asset::TitleStage);
        let mut t = Title::new(self.rom);
        self.until(start + 61)?;
        self.reveal(&mut t)?;
        let mut page = Page::Main;
        let mut row = 0;
        let mut timeout = if short { 300 } else { 2400 };
        let mut s = self.menu_settings();
        let mut disabled = [false; 5];
        let result = 'menu: loop {
            self.host.game_menu = page != Page::Main;
            disabled.fill(false);
            let labels = match page {
                Page::Main => [Asset::TitleNew, Asset::TitleLoad, Asset::TitleOptions]
                    .map(Some)
                    .to_vec(),
                Page::Saves => {
                    let backup = self.devices.backup();
                    disabled[0] = !valid_slot(&backup);
                    disabled[1] = !valid_slot(&backup[STRIDE..]);
                    [
                        Asset::TitleSlotOne,
                        Asset::TitleSlotTwo,
                        Asset::TitleSlotsExit,
                    ]
                    .map(Some)
                    .to_vec()
                }
                Page::Options => s.labels().to_vec(),
            };
            let flags = &disabled[..labels.len()];
            if flags[row] {
                row = move_row(row, false, flags)
            }
            self.mark(&format!("{page:?} row {row}"));
            t.draw(self.rom, &labels, flags, row);
            loop {
                self.title_frame(&mut t)?;
                timeout -= 1;
                if timeout == 0 {
                    break 'menu Choice::Demo;
                }
                let keys = self.host.pressed;
                if page != Page::Main && keys & 0x2000 != 0 {
                    row = labels.len() - 1; // Back is the last row on both submenus.
                    break;
                }
                if keys & 0x8000 != 0 && self.host.mouse.pressed == Some(0) {
                    let Some([x, y]) = self.host.mouse.position else {
                        continue;
                    };
                    let target = (y as usize).saturating_sub(124) / 16;
                    if !(60..220).contains(&x) || y < 124 || target >= flags.len() || flags[target]
                    {
                        continue;
                    }
                    row = target;
                    t.draw(self.rom, &labels, flags, row);
                }
                if keys & 0x9000 != 0 {
                    break;
                }
                if keys & 0x2c00 != 0 {
                    self.command(7, 0x2209)?;
                    timeout = 2400;
                    row = move_row(row, keys & 0x800 != 0, flags);
                    t.draw(self.rom, &labels, flags, row);
                    self.mark(&format!("{page:?} row {row}"));
                }
            }
            self.command(7, 0x2208)?;
            t.text(0x410 + row * 128, b" ", 0);
            match (page, row) {
                (Page::Main, 0) => break Choice::New,
                (Page::Main, 1) => page = Page::Saves,
                (Page::Main, 2) => page = Page::Options,
                (Page::Options, 3) => {
                    self.host.port_options();
                    timeout = 2400;
                    continue;
                }
                (Page::Saves, 2) | (Page::Options, 4) => page = Page::Main,
                (Page::Saves, i) => break Choice::Slot(i),
                (Page::Options, i) => {
                    s.toggle(i);
                    self.save_settings(s);
                    self.apply_sound()?;
                    self.mark(&format!("{s:?}"));
                    continue;
                }
                _ => unreachable!(),
            }
            row = 0;
        };
        self.host.game_menu = false;
        if result != Choice::Demo {
            for i in 0..32 {
                if i % 4 == 2 {
                    let offset = 0x400 + row * 128;
                    for c in t.map[offset..offset + 64].chunks_exact_mut(2) {
                        c[1] ^= 12
                    }
                }
                self.title_frame(&mut t)?;
            }
        }
        self.command(2, 0)?;
        for b in (0..16).rev() {
            set(&mut self.devices, Brightness, b);
            self.title_frame(&mut t)?
        }
        set(&mut self.devices, Brightness, DARK);
        self.host.title_menu = false;
        self.host.sides(crate::render::renderer::Sides::Black);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_and_skip() {
        assert_eq!(move_row(0, true, &[false, false, false]), 2);
        assert_eq!(move_row(2, false, &[true, true, false]), 2);
        assert_eq!(move_row(0, false, &[false, true, false]), 2);
    }
    #[test]
    fn slot_check_rejects_modified_payload() {
        let mut data = [0u8; 0xf04];
        assert!(!valid_slot(&data));
        // An all-zero payload leaves the two sums at 0 and 0xAD.
        data[..2].copy_from_slice(&(0xad52u16 ^ 0xabe6).to_le_bytes());
        assert!(valid_slot(&data));
        data[10] = 1;
        assert!(!valid_slot(&data));
    }
}
