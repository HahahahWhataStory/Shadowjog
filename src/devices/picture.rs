//! Whole-frame scene snapshots. The clock schedules input, fades and frame
//! boundaries independently of either renderer.
use crate::devices::Clock;
use crate::devices::line_effects::Change;
use std::rc::Rc;
use super_sabicom::context::Timing;

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 224;
/// Room for a 52-pixel reflection and its source above the ground, plus blur.
pub const REFLECTION_TOP: i32 = 112;
/// Present all 400 source columns at 16:9 in a window. Raw captures keep square pixels.
pub fn display_width(wide: bool) -> f32 {
    if wide {
        HEIGHT as f32 * 16. / 9.
    } else {
        WIDTH as f32
    }
}
pub const SHEET_BYTES: usize = 0x10000;
/// Packed palette indices for both formats. Each tile occupies 64 texels.
pub const ATLAS: usize = 6 * SHEET_BYTES;
fn decode(bytes: &[u8]) -> Rc<[u8]> {
    let mut atlas = vec![0; ATLAS];
    for (pairs, start) in [(2, 0), (1, 2 * SHEET_BYTES)] {
        for (src, tile) in bytes
            .chunks_exact(16 * pairs)
            .zip(atlas[start..].chunks_exact_mut(64))
        {
            for y in 0..8 {
                let mut planes = [0u8; 4];
                planes[..2].copy_from_slice(&src[y * 2..y * 2 + 2]);
                if pairs == 2 {
                    planes[2..].copy_from_slice(&src[16 + y * 2..18 + y * 2])
                }
                let [a, b, c, d] = planes;
                for x in 0..8 {
                    let bit = 7 - x;
                    tile[8 * y + x] = (a >> bit & 1)
                        | ((b >> bit & 1) << 1)
                        | ((c >> bit & 1) << 2)
                        | ((d >> bit & 1) << 3)
                }
            }
        }
    }
    atlas.into()
}
pub const SPRITES: usize = 128;
/// Columns that a wide picture has more on each side. 400 x 224 is close to 16:9.
pub const MARGIN: i32 = 72;
/// Ranks between two of the game's sprites, for those beside the screen.
const BETWEEN: u32 = 256;

/// How one row of the picture looks. `Setting` explains the fields. The layout
/// is that of `Row` in scene.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Row {
    pub brightness: u8,
    pub sprite_tiles: u8,
    pub mode: u8,
    pub unused: u8,
    pub maps: [u8; 4],
    pub tiles: [u8; 4],
    /// Column and row of each layer at the left end.
    pub scroll: [[u16; 2]; 4],
    pub windows: [u8; 4],
    pub edges: [u8; 4],
    pub window_logic: [u8; 2],
    pub blend_source: u8,
    pub blend_mode: u8,
    pub main_layers: u8,
    pub sub_layers: u8,
    pub masked_main: u8,
    pub masked_sub: u8,
    /// Five bits each for red, green and blue.
    pub blend_color: u32,
}
impl Row {
    fn blank(&self) -> bool {
        self.brightness & 0x80 != 0
    }
    /// The game uses modes 0 and 1.
    fn drawable(&self) -> bool {
        self.blank() || self.mode & 7 < 2
    }
    /// The settings for the row `y` of the picture.
    fn at(mut self, y: usize) -> Self {
        for [x, down] in &mut self.scroll {
            *x &= 1023;
            *down = y as u16 + 1 + (*down & 1023)
        }
        self
    }
}
/// The layout is that of the vertex shader's input.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Sprite {
    pub x: i32,
    pub y: i32,
    pub size: u32,
    /// Tile and attributes, then `Row::sprite_tiles`.
    pub look: u32,
    /// Sprites of a lower rank are in front, whatever their priority.
    pub rank: u32,
    pub shader: u32,
}
/// Source graphics in combined-tile coordinates. Bit 14 mirrors X, bit 15 mirrors Y.
/// The shader reads the header followed by 64 pixels as packed 16-bit words.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TileSources {
    pub top: u16,
    pub pixels: [u16; 64],
}
impl TileSources {
    pub const EMPTY: Self = Self {
        top: 0,
        pixels: [0; 64],
    };
}

/// The whole map of a scene. The game's screen shows a part of it.
#[derive(Clone)]
pub struct Map {
    /// Both layers, column by column, in the format of the tile maps.
    pub cells: Rc<[u16]>,
    pub scene_id: u16,
    pub map_id: u16,
    /// Only built for maps with a registered effect.
    pub sources: Option<Rc<[TileSources]>>,
    /// Packed meshes, if the effect asks for them.
    pub surfaces: Option<Rc<[u32]>>,
    pub effect: Option<crate::scripts::effects::Snapshot>,
    pub camera: [i32; 2],
    /// Windows cover the whole screen, so the sides are black.
    pub covered: bool,
    /// Sprites beside the screen, each with the number of the game's sprite
    /// that comes after it.
    pub sprites: Vec<(u32, Sprite)>,
    /// Actor parts in draw order, including those above the visible frame.
    pub actors: Vec<Sprite>,
}
#[derive(Clone)]
pub struct Picture {
    pub rows: [Row; HEIGHT],
    pub sprites: Vec<Sprite>,
    pub memory: Rc<[u8]>,
    pub atlas: Rc<[u8]>,
    pub colors: [u16; 256],
    /// What lies beside the screen, while a scene is played.
    pub map: Option<Map>,
}
impl Default for Picture {
    fn default() -> Self {
        let dark = Row {
            brightness: 0x80,
            ..Row::default()
        };
        Self {
            rows: [dark; HEIGHT],
            sprites: vec![],
            memory: vec![0; SHEET_BYTES].into(),
            atlas: vec![0; ATLAS].into(),
            colors: [0; 256],
            map: None,
        }
    }
}
impl Picture {
    /// Whether the renderer knows everything that the picture needs.
    pub fn drawable(&self) -> bool {
        self.rows.iter().all(Row::drawable)
    }
    /// Whether any row is lit. It can still be black.
    pub fn lit(&self) -> bool {
        self.rows
            .iter()
            .any(|l| !l.blank() && l.brightness & 15 != 0)
    }
}

#[derive(Clone, Copy, Default)]
struct Object {
    x: i32,
    y: i32,
    look: u16,
    large: bool,
}
/// The tiles as the game stores them, and decoded for the renderers.
type Sheets = (Rc<[u8]>, Rc<[u8]>);
struct Recorder {
    /// The settings so far.
    now: Row,
    colors: [u16; 256],
    sheet: Vec<u8>,
    objects: [Object; SPRITES],
    /// Frame, line and dot that the beam has reached.
    beam: (u64, u32, u32),
    /// The tile memory in its present state, if a picture has used it.
    memory: Option<Sheets>,
    /// The picture of this frame, once the display is on.
    current: Option<Picture>,
    finished: Picture,
    map: Option<Map>,
}
impl Default for Recorder {
    fn default() -> Self {
        Self {
            now: Row::default(),
            colors: [0; 256],
            sheet: vec![0; SHEET_BYTES],
            objects: [Object::default(); SPRITES],
            beam: (0, 0, 0),
            memory: None,
            current: None,
            finished: Default::default(),
            map: None,
        }
    }
}
impl Recorder {
    /// Latch one complete scene at the first visible row. A late fade-in
    /// should still show the entire image.
    fn follow(&mut self, now: (u64, u32, u32)) -> bool {
        let (frame, y, x) = now;
        let (previous, line, dot) = self.beam;
        // A long wait may cross the remaining visible rows and the frame
        // boundary together. Finish that scene before starting the next.
        let first = (line + u32::from(dot >= 22)).max(1);
        if self.current.is_none()
            && !self.now.blank()
            && first <= HEIGHT as u32
            && (previous, first, 22) <= now
        {
            self.beam = (previous, first, 22);
            return true;
        }
        if previous != frame {
            self.finished = self.current.take().unwrap_or_default();
            self.beam = (previous + 1, 0, 0);
            return self.follow(now);
        }
        self.beam = (frame, y, x);
        false
    }
    /// Take the picture. Row effects give the row of each change, from the top
    /// down.
    fn take(&mut self, changes: &[Change]) {
        let mut settings = self.now;
        let mut changes = changes.iter().peekable();

        let rows = std::array::from_fn(|y| {
            while let Some(c) = changes.next_if(|c| c.row <= y) {
                settings.change(c.setting, c.value)
            }
            settings.at(y)
        });
        let (memory, atlas) = self
            .memory
            .get_or_insert_with(|| (self.sheet[..].into(), decode(&self.sheet)));
        self.current = Some(Picture {
            rows,
            memory: memory.clone(),
            atlas: atlas.clone(),
            colors: self.colors,
            sprites: self.sprites(),
            map: self.map.clone().map(|m| self.beside(m)),
        })
    }
    /// Give the sprites beside the screen their places between the others.
    fn beside(&self, mut map: Map) -> Map {
        let select = u32::from(self.now.sprite_tiles) << 16;
        for (i, sprite) in map.actors.iter_mut().enumerate() {
            sprite.look |= select;
            sprite.rank = i as u32;
        }
        let (mut last, mut count) = (0, 0);
        for (slot, s) in &mut map.sprites {
            count = if *slot == last { count + 1 } else { 1 };
            last = *slot;
            s.look |= select;
            s.rank = (*slot * BETWEEN + count.min(BETWEEN - 1)).saturating_sub(BETWEEN / 2)
        }
        map
    }
    /// All sprites, without the original's limits for each line.
    fn sprites(&self) -> Vec<Sprite> {
        let select = self.now.sprite_tiles;
        let sizes = [(8, 16), (8, 32), (8, 64), (16, 32), (16, 64), (32, 64)];
        let (small, large) = sizes[(select as usize >> 5).min(5)];
        let one = |rank: usize| {
            let obj = self.objects[rank];
            Sprite {
                x: obj.x,
                y: obj.y,
                size: if obj.large { large } else { small },
                look: obj.look as u32 | (select as u32) << 16,
                shader: 0,
                rank: rank as u32 * BETWEEN + BETWEEN / 2,
            }
        };
        (0..SPRITES).map(one).collect()
    }
}

#[derive(Clone, Copy)]
pub enum Target {
    /// Offset and stride in words.
    Tiles(u16, u16),
    Palette(u8),
    Sprites,
    Pointer,
}

#[derive(Default)]
pub struct Video {
    recorder: Recorder,
}
impl Video {
    pub fn tick(&mut self, clock: &mut Clock) -> bool {
        clock.advance_frame();
        let c = clock.counter();
        self.recorder.follow((c.frame, c.y, c.x))
    }
    pub fn take(&mut self, changes: &[Change]) {
        self.recorder.take(changes)
    }
    /// The settings from now on.
    pub fn settings(&mut self) -> &mut Row {
        &mut self.recorder.now
    }
    /// Update an entire asset in one operation.
    pub fn upload(&mut self, target: Target, data: &[u8]) {
        let r = &mut self.recorder;
        match target {
            Target::Tiles(dest, stride) => {
                let mut at = (dest as usize * 2) & 65535;
                if stride == 1 && at + data.len() <= SHEET_BYTES {
                    if r.sheet[at..at + data.len()] != *data {
                        r.sheet[at..at + data.len()].copy_from_slice(data);
                        r.memory = None;
                    }
                } else {
                    for pair in data.chunks(2) {
                        r.sheet[at..at + pair.len()].copy_from_slice(pair);
                        at = (at + stride as usize * 2) & 65535;
                    }
                    r.memory = None;
                }
            }
            Target::Palette(first) => {
                for (i, pair) in data.chunks_exact(2).enumerate() {
                    r.colors[(first as usize + i) & 255] = u16::from_le_bytes([pair[0], pair[1]]);
                }
            }
            Target::Sprites => {
                for (id, obj) in r.objects.iter_mut().enumerate() {
                    let [x, y, tile, look] = *data[4 * id..].first_chunk().unwrap();
                    let flags = data[512 + id / 4] >> (2 * (id % 4));
                    *obj = Object {
                        x: x as i32 - 256 * (flags as i32 & 1),
                        y: if y < 239 { y as i32 } else { y as i32 - 256 },
                        large: flags & 2 != 0,
                        look: u16::from_le_bytes([tile, look]),
                    };
                }
            }
            Target::Pointer => {
                let obj = &mut r.objects[0];
                obj.x = data[0] as i32 + (obj.x & !255);
                obj.y = if data[1] < 239 {
                    data[1] as i32
                } else {
                    data[1] as i32 - 256
                };
                if data.len() == 4 {
                    obj.look = u16::from_le_bytes([data[2], data[3]])
                }
            }
        }
    }
    /// The pointer can also be beside the screen, where a byte cannot put it.
    pub fn place_pointer(&mut self, x: i32) {
        self.recorder.objects[0].x = x
    }
    pub fn glyph(&self, dest: u16) -> [u8; 16] {
        std::array::from_fn(|i| self.recorder.sheet[(dest as usize * 2 + i) & 65535])
    }
    pub fn style_sprites(&mut self, styles: &[u32; 128]) {
        for (sprite, &style) in self.recorder.finished.sprites.iter_mut().zip(styles) {
            sprite.shader = style
        }
    }
    pub fn map(&mut self) -> &mut Option<Map> {
        &mut self.recorder.map
    }
    /// The last complete picture.
    pub fn picture(&self) -> &Picture {
        &self.recorder.finished
    }
}
