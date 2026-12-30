//! How the layers, sprites and colors are put together. The game changes one
//! setting at a time, or lets a table change some of them from row to row.
use crate::devices::picture::Row;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    X,
    Y,
}
/// Layers count from 0. Where a value covers several layers, bits 0 to 3 are
/// the layers and bit 4 is the sprites.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    /// 0 to 15. `DARK` turns the picture off.
    Brightness,
    /// Where the tiles of sprites start, and how large sprites are.
    SpriteTiles,
    /// The number of layers and colors, and whether layer 2 goes in front.
    /// Bits 4 to 7 give a layer tiles of 16 pixels.
    Mode,
    /// Where the map of a layer starts, and in the low bits its size.
    LayerMap(usize),
    /// Where the tiles of two layers start. 0 is for the first two.
    LayerTiles(usize),
    Scroll(usize, Axis),
    /// Which windows cut two layers, and on which side. 2 is for the sprites
    /// and the colors.
    Windows(usize),
    /// Left and right edge of the first window, then of the second.
    WindowEdge(usize),
    /// How two windows combine, for the layers and for the rest.
    WindowLogic(usize),
    MainLayers,
    /// Layers that only blend with the main ones.
    SubLayers,
    /// Layers of either kind that the windows cut.
    MaskedMain,
    MaskedSub,
    /// Whether to blend with the other layers or with one color, and where.
    BlendSource,
    /// Layers that blend. Bit 6 halves the result, bit 7 subtracts.
    BlendMode,
    /// A level from 0 to 31, and bits 5 to 7 for red, green and blue.
    BlendColor,
}
use Setting::*;
/// The value of `Brightness` for no picture.
pub const DARK: u16 = 128;

/// What a list of set-up commands can change.
pub enum Port {
    Setting(Setting),
    /// The number of the color that comes next.
    ColorNumber,
    /// Half of a color.
    Color,
}
impl Port {
    /// The lists of the original name what they change by a number.
    pub fn decode(number: u16) -> Option<Self> {
        Some(Self::Setting(match number {
            0x2121 => return Some(Self::ColorNumber),
            0x2122 => return Some(Self::Color),
            0x2100 => Brightness,
            0x2101 => SpriteTiles,
            0x2105 => Mode,
            0x2107..=0x210a => LayerMap((number - 0x2107) as usize),
            0x210b..=0x210c => LayerTiles((number - 0x210b) as usize),
            0x210d => Scroll(0, Axis::X),
            0x212c => MainLayers,
            0x212d => SubLayers,
            0x2130 => BlendSource,
            0x2131 => BlendMode,
            0x2132 => BlendColor,
            _ => return None,
        }))
    }
}
impl Setting {
    /// How many bytes the original writes for it.
    pub fn bytes(self) -> u64 {
        if matches!(self, Scroll(..)) { 2 } else { 1 }
    }
}
impl Row {
    pub fn change(&mut self, setting: Setting, value: u16) {
        let v = value as u8;
        match setting {
            Brightness => self.brightness = v,
            SpriteTiles => self.sprite_tiles = v,
            Mode => self.mode = v,
            LayerMap(layer) => self.maps[layer] = v,
            LayerTiles(pair) => self.tiles[2 * pair..][..2].copy_from_slice(&[v & 15, v >> 4]),
            Scroll(layer, axis) => self.scroll[layer][axis as usize] = value,
            Windows(i) => self.windows[i] = v,
            WindowEdge(i) => self.edges[i] = v,
            WindowLogic(i) => self.window_logic[i] = v,
            BlendSource => self.blend_source = v,
            BlendMode => self.blend_mode = v,
            MainLayers => self.main_layers = v,
            SubLayers => self.sub_layers = v,
            MaskedMain => self.masked_main = v,
            MaskedSub => self.masked_sub = v,
            BlendColor => {
                for i in 0..3 {
                    if v & (0x20 << i) != 0 {
                        self.blend_color =
                            self.blend_color & !(31 << (5 * i)) | (v as u32 & 31) << (5 * i)
                    }
                }
            }
        }
    }
}
