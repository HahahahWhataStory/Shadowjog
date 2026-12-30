//! Scene assets and display settings.
use crate::assets::{Asset, Assets, Place, word};
use crate::devices::Devices;
use crate::devices::picture::Target;
use crate::devices::settings::{Axis, DARK, Port, Setting, Setting::*};
use crate::state::tables::{Buffer, Source};

/// Change a setting at once. The introductory scenes keep time by frames.
pub fn set(hw: &mut Devices, setting: Setting, value: u16) {
    hw.video.settings().change(setting, value)
}
pub fn tiles(hw: &mut Devices, dest: u16, data: &[u8]) {
    hw.upload(Target::Tiles(dest, 1), data)
}
pub fn colors(hw: &mut Devices, index: u8, data: &[u8]) {
    hw.upload(Target::Palette(index), data)
}
pub fn sprites(hw: &mut Devices, objects: &[u8; 544]) {
    hw.upload(Target::Sprites, objects)
}
pub fn hidden() -> [u8; 544] {
    let mut o = [0; 544];
    for s in o[..512].chunks_exact_mut(4) {
        s[0] = 255;
        s[1] = 240
    }
    o
}
/// Layers of the title and the films: number, map and tiles.
pub const STAGE_LAYERS: [(Setting, u16); 8] = [
    (LayerMap(0), 0),
    (LayerMap(1), 4),
    (LayerMap(2), 8),
    (LayerTiles(0), 0x24),
    (LayerTiles(1), 1),
    (SpriteTiles, 0x43),
    (Mode, 9),
    (MainLayers, 0x17),
];
pub fn reset(hw: &mut Devices) {
    *hw.video.settings() = Default::default();
    set(hw, Brightness, DARK);
    set(hw, BlendSource, 0x30);
    tiles(hw, 0, &[0; 65536]);
    colors(hw, 0, &[0; 512]);
    sprites(hw, &hidden());
    for (setting, v) in STAGE_LAYERS {
        set(hw, setting, v)
    }
}
// A list of commands that sets up a scene.
pub fn scene(hw: &mut Devices, rom: Assets, list: Asset) {
    let mut p = rom.at(list);
    let mut staging = vec![0; 65536];
    loop {
        let len = match p[0] {
            0 => return,
            // The number of a handler. These scenes have a loop of their own.
            2 => 5,
            3 => {
                let data = rom.unpack(Place::linked(p[5], word(p, 3)));
                staging[..data.len()].copy_from_slice(&data);
                tiles(hw, word(p, 1), &staging[..word(p, 7) as usize]);
                9
            }
            4 => {
                let src = Place::linked(p[3], word(p, 5));
                colors(hw, p[2], &rom.at(src)[..p[1] as usize * 2]);
                7
            }
            // Some setup lists embed a palette as consecutive command 5s.
            5 if matches!(Port::decode(word(p, 1)), Some(Port::ColorNumber)) => {
                let mut palette = vec![];
                let mut len = 4;
                while p[len] == 5 && matches!(Port::decode(word(p, len + 1)), Some(Port::Color)) {
                    palette.push(p[len + 3]);
                    len += 4
                }
                colors(hw, p[3], &palette);
                len
            }
            5 => {
                let Some(Port::Setting(setting)) = Port::decode(word(p, 1)) else {
                    panic!("{list:?}: unknown setting {}", word(p, 1))
                };
                // The two bytes of a position come as two commands.
                let long = setting.bytes() == 2;
                let high = if long { p[7] } else { 0 };
                set(hw, setting, u16::from_le_bytes([p[3], high]));
                if long { 8 } else { 4 }
            }
            cmd => panic!("{list:?}: unknown command {cmd}"),
        };
        p = &p[len..];
    }
}

// Timed graphics operations for the engine. The introductory scenes above
// draw immediately. During play the frame scheduler accounts for drawing time.
impl Devices {
    pub fn queue_tiles(&mut self, dest: u16, source: Source, bytes: u16) {
        self.blit(Target::Tiles(dest, 1), source, bytes, false, 11)
    }
    pub fn set_sprite_tiles(&mut self, base: u16) {
        self.set(SpriteTiles, base);
        self.setting_time(1)
    }
    pub fn clear_text_scroll(&mut self) {
        self.set(Scroll(2, Axis::Y), 0);
        self.set(Scroll(2, Axis::X), 0)
    }
    pub fn begin_window_mask(&mut self, table: Buffer) {
        self.set(Windows(0), 0x22);
        self.set(Windows(1), 0x22);
        self.set(WindowLogic(0), 0);
        self.set(WindowLogic(1), 0);
        self.line_effect(
            0,
            crate::devices::line_effects::Effect::Edges,
            Source::Table(table),
        );
    }
}
