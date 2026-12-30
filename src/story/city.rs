//! Horizontal parallax, two timed sprite layers,
//! then the vertical pan with a widening hardware window.
use crate::Game;
use crate::Result;
use crate::assets::Assets;
use crate::assets::{Asset, Place};
use crate::devices::Devices;
use crate::devices::settings::{Axis, Setting::*};
use crate::devices::video::*;
use crate::state::tables::{CITY_WINDOW, Source};

/// The assets count the pages of the city's map from here.
const PAGES: usize = 0x4684;

#[derive(Clone, Copy)]
struct Effect {
    animation: usize,
    x: i32,
    y: i32,
}
struct Sky {
    groups: [[Option<Effect>; 8]; 2],
    events: [Place; 2],
    tick: usize,
    objects: [u8; 544],
}
impl Sky {
    fn new(r: Assets) -> Self {
        let mut s = Self {
            groups: [[None; 8]; 2],
            events: [Asset::FlyerPathLeft, Asset::FlyerPathRight].map(Place::from),
            tick: 0,
            objects: hidden(),
        };
        for (i, p) in (0..4).map(|i| Asset::Flyers + 6 * i).enumerate() {
            s.groups[0][i] = Some(Effect {
                animation: 60 + r.u16(p) as usize,
                x: (r.u16(p + 2) / 2) as i32,
                y: 56 + (r.u16(p + 4) / 2) as i32,
            });
        }
        s
    }
    fn update(&mut self, game: &mut Game, camera: u16) -> Result {
        let rom = game.rom;
        let mut next = hidden();
        let mut used = 0;
        sprites(&mut game.devices, &self.objects);
        for group in 0..2 {
            let divisor = 4 << group;
            let scroll = camera as i32 / divisor;
            for slot in self.groups[group].iter_mut().rev() {
                let Some(e) = slot else { continue };
                let id = rom.u16(Asset::FlyerPoses + e.animation) as usize;
                let width = rom.u16(Asset::PictureWidths + 2 * id) as i32;
                let height = rom.u16(Asset::PictureHeights + 2 * id) as i32;
                let x = e.x - scroll - rom.u16(Asset::PictureLeft + 2 * id) as i16 as i32;
                let y = e.y - rom.u16(Asset::PictureTop + 2 * id) as i16 as i32;
                let tile = rom.u16(Asset::PictureTiles + 2 * id) | [0x2000, 0x1200][group];
                if x >= -width * 8 && x < 256 {
                    for row in 0..height {
                        for col in 0..width {
                            let left = x + 8 * col;
                            let attr = tile + (16 * row + col) as u16;
                            next[used * 4..used * 4 + 4].copy_from_slice(&[
                                left as u8,
                                (y + 8 * row) as u8,
                                attr as u8,
                                (attr >> 8) as u8,
                            ]);
                            if !(0..256).contains(&left) {
                                next[512 + used / 4] |= 1 << (2 * (used % 4))
                            }
                            used += 1
                        }
                    }
                }
                if self.tick.is_multiple_of(divisor as usize) {
                    e.animation += 2;
                    match rom.u16(Asset::FlyerPoses + e.animation) {
                        0xfffe if group == 0 => e.animation = 60,
                        0x8000.. => *slot = None,
                        _ => {}
                    }
                }
            }
            let p = &mut self.events[group];
            while rom.u16(*p) as usize == self.tick {
                let x = (rom.u16(*p + 2) / 2) as i32;
                let y = (rom.u16(*p + 4) / 2) as i32 + [56, 53][group];
                if let Some(i) = self.groups[group].iter().rposition(Option::is_none) {
                    self.groups[group][i] = Some(Effect {
                        animation: group * 40,
                        x,
                        y,
                    });
                    if group == 0 {
                        let pan = ((x - scroll + 64) >> 5) & 15;
                        game.command(
                            7,
                            rom.u16(Asset::BlastSides + pan as usize * 2)
                                | rom.u16(Asset::BlastSounds + (i % 4) * 2),
                        )?;
                    }
                }
                *p += 6;
            }
        }
        self.objects = next;
        self.tick += 1;
        Ok(())
    }
}
fn window(hw: &mut Devices, rom: Assets) {
    for (i, v) in rom.at(Asset::CityWindow)[..13].iter().enumerate() {
        CITY_WINDOW.set(hw, i as u32, *v)
    }
    hw.line_effect(
        7,
        crate::devices::line_effects::Effect::Edges,
        Source::Table(CITY_WINDOW),
    );
    hw.set_line_channels(128);
    for (a, v) in [
        (Windows(0), 0x33),
        (Windows(1), 3),
        (Windows(2), 3),
        (MaskedMain, 0x17),
    ] {
        set(hw, a, v)
    }
}
fn page(hw: &mut Devices, r: Assets, pages: &[u8], entry: Place) {
    let offset = r.u16(entry + 2) as usize - PAGES;
    tiles(hw, r.u16(entry + 4), &pages[offset..offset + 2048]);
}
impl Game<'_> {
    fn end_movie(&mut self, complete: bool) -> Result<bool> {
        if !complete {
            self.command(2, 0)?
        }
        self.fade(false)?;
        self.devices.set_line_channels(0);
        if complete {
            self.wait_port(2, 0)?
        }
        Ok(complete)
    }
    pub fn city(&mut self) -> Result<bool> {
        let rom = self.rom;
        self.mark("Skyline");
        let start = self.host.frame;
        self.prepare(Asset::CityStage);
        let mut pages = vec![0; 0x3800];
        for p in (0..5).map(|i| Asset::CityMaps + 6 * i) {
            let bytes = rom.unpack(rom.follow(p));
            let dest = rom.u16(p + 4) as usize - PAGES;
            pages[dest..dest + bytes.len()].copy_from_slice(&bytes);
        }
        for high in pages[0x3001..0x3800].iter_mut().step_by(2) {
            *high |= 0x20
        }
        let mut sky = Sky::new(rom);
        self.until(start + 94)?;
        self.wait_port(2, 0)?;
        window(&mut self.devices, rom);
        for t in 0..68 {
            sky.update(self, 0)?;
            set(&mut self.devices, Brightness, t.min(15));
            self.frame()?;
            if t >= 16 && self.host.held != 0 {
                return self.end_movie(false);
            }
        }
        scene(&mut self.devices, rom, Asset::SkylineStage);
        let mut speed = 0u16;
        let mut distance = 0u32;
        let mut transfer = Place::from(Asset::CityTransfers);
        while distance >> 16 < 0x401 {
            let hw = &mut self.devices;
            let x = (distance >> 16) as u16;
            set(hw, Scroll(0, Axis::X), x);
            set(hw, Scroll(1, Axis::X), x / 4);
            set(hw, Scroll(2, Axis::X), x / 8);
            speed = speed.saturating_add(2000);
            distance += speed as u32;
            let pos = (distance >> 16) as u16;
            if pos == rom.u16(transfer) {
                page(hw, rom, &pages, transfer);
                transfer += 6
            }
            sky.update(self, pos)?;
            self.frame()?;
            if self.host.held != 0 {
                return self.end_movie(false);
            }
        }
        let building = rom.unpack(Asset::Building);
        pages[..building.len()].copy_from_slice(&building);
        for _ in 0..11 {
            sky.update(self, 0x401)?;
            self.frame()?
        }
        self.mark("Building");
        scene(&mut self.devices, rom, Asset::BuildingStage);
        sprites(&mut self.devices, &sky.objects);
        let mut velocity = 0u16;
        let mut pos = 0u16;
        let mut aperture = 56;
        let mut block = Place::from(Asset::SkylineRows);
        let mut blend = 0;
        while pos < 0x7800 {
            velocity = (velocity + 1).min(176);
            pos += velocity / 4;
            let hw = &mut self.devices;
            set(hw, Scroll(0, Axis::Y), pos / 4);
            if pos / 8 < 120 {
                set(hw, Scroll(1, Axis::Y), pos / 8)
            } else {
                colors(hw, 16, &[0; 96])
            }
            if pos > rom.u16(block) {
                page(hw, rom, &pages, block);
                block += 6
            }
            if pos >= 550 && aperture > 1 {
                aperture -= 1;
                CITY_WINDOW.set(hw, 0, aperture);
                CITY_WINDOW.set(hw, 3, 112 - aperture);
                CITY_WINDOW.set(hw, 6, 112 - aperture);
            }
            if pos >= 1000 {
                set(hw, MainLayers, 1)
            }
            // The three timed blends are synchronized by SPC port 2.
            if pos >= 3500 && blend < 270 && (blend % 90 != 0 || hw.receive_port(2) == 0) {
                if blend % 90 == 0 {
                    if blend == 0 {
                        set(hw, LayerTiles(0), 0x13)
                    }
                    set(hw, Scroll(1, Axis::Y), [0x9c, 0xbe, 0xdf][blend / 90]);
                    set(hw, SubLayers, 2);
                    set(hw, BlendSource, 2);
                    set(hw, BlendMode, 0x41)
                }
                if blend % 90 == 89 {
                    set(hw, SubLayers, 0)
                }
                blend += 1;
            }
            self.frame()?;
            if self.host.held != 0 {
                return self.end_movie(false);
            }
        }
        self.end_movie(true)
    }
}
