//! Lists and pictures that the game works on: tiles, maps, sprites, row effects,
//! text and the entries of menus. Every table is an array of its own. Offsets
//! are in bytes, as in the assets. Reading past the end gives zero, and writing
//! there does nothing, but see Table::neighbor.
use crate::Game;
use crate::assets::Place;
use crate::devices::Devices;

/// Whoever can reach the devices.
pub(crate) trait Memory {
    fn devices(&mut self) -> &mut Devices;
}
impl Memory for Devices {
    fn devices(&mut self) -> &mut Devices {
        self
    }
}
impl Memory for Game<'_> {
    fn devices(&mut self) -> &mut Devices {
        &mut self.devices
    }
}

/// A table, or the rest of one from some byte on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Buffer {
    pub(crate) table: Table,
    from: u32,
}
impl Buffer {
    pub(crate) const fn at(self, offset: u32) -> Self {
        Self {
            table: self.table,
            from: self.from.wrapping_add(offset),
        }
    }
    /// An offset from the start of the table.
    pub(crate) fn index(self, i: u32) -> usize {
        self.from.wrapping_add(i) as usize
    }
    pub(crate) fn get(self, m: &mut impl Memory, i: u32) -> u8 {
        m.devices().table(self, i, false, None) as u8
    }
    pub(crate) fn set(self, m: &mut impl Memory, i: u32, v: u8) {
        m.devices().table(self, i, false, Some(v as u16));
    }
    pub(crate) fn word(self, m: &mut impl Memory, i: u32) -> u16 {
        m.devices().table(self, i, true, None)
    }
    pub(crate) fn set_word(self, m: &mut impl Memory, i: u32, v: u16) {
        m.devices().table(self, i, true, Some(v));
    }
}

/// What a transfer reads.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Source {
    Asset(Place),
    Table(Buffer),
}

/// The contents of a table.
pub(crate) enum Cells<'a> {
    Bytes(&'a [u8]),
    Words(&'a [u16]),
}
pub(crate) enum CellsMut<'a> {
    Bytes(&'a mut [u8]),
    Words(&'a mut [u16]),
}
impl Cells<'_> {
    pub(crate) fn byte(&self, i: usize) -> Option<u8> {
        match self {
            Self::Bytes(b) => b.get(i).copied(),
            Self::Words(w) => Some(w.get(i / 2)?.to_le_bytes()[i % 2]),
        }
    }
    pub(crate) fn word(&self, i: usize) -> Option<u16> {
        match self {
            Self::Words(w) if i.is_multiple_of(2) => w.get(i / 2).copied(),
            _ => Some(u16::from_le_bytes([self.byte(i)?, self.byte(i + 1)?])),
        }
    }
}
impl CellsMut<'_> {
    fn view(&self) -> Cells<'_> {
        match self {
            Self::Bytes(b) => Cells::Bytes(b),
            Self::Words(w) => Cells::Words(w),
        }
    }
    /// The value read or written, or None outside the table.
    pub(crate) fn access(&mut self, i: usize, word: bool, write: Option<u16>) -> Option<u16> {
        match write {
            None if word => self.view().word(i),
            None => self.view().byte(i).map(u16::from),
            Some(v) if word => self.put_word(i, v).then_some(v),
            Some(v) => self.put(i, v as u8).then_some(v & 255),
        }
    }
    /// False for an offset outside the table, which stays as it is.
    pub(crate) fn put(&mut self, i: usize, v: u8) -> bool {
        match self {
            Self::Bytes(b) => b.get_mut(i).map(|b| *b = v).is_some(),
            Self::Words(w) => (w.get_mut(i / 2))
                .map(|w| {
                    let mut bytes = w.to_le_bytes();
                    bytes[i % 2] = v;
                    *w = u16::from_le_bytes(bytes)
                })
                .is_some(),
        }
    }
    pub(crate) fn put_word(&mut self, i: usize, v: u16) -> bool {
        if let Self::Words(w) = self
            && i.is_multiple_of(2)
        {
            return w.get_mut(i / 2).map(|w| *w = v).is_some();
        }
        let [low, high] = v.to_le_bytes();
        // Upper half first, so that a word across the end changes nothing.
        self.put(i + 1, high) && self.put(i, low)
    }
}
trait Cell: Sized {
    fn view(cells: &[Self]) -> Cells<'_>;
    fn view_mut(cells: &mut [Self]) -> CellsMut<'_>;
}
impl Cell for u8 {
    fn view(cells: &[Self]) -> Cells<'_> {
        Cells::Bytes(cells)
    }
    fn view_mut(cells: &mut [Self]) -> CellsMut<'_> {
        CellsMut::Bytes(cells)
    }
}
impl Cell for u16 {
    fn view(cells: &[Self]) -> Cells<'_> {
        Cells::Words(cells)
    }
    fn view_mut(cells: &mut [Self]) -> CellsMut<'_> {
        CellsMut::Words(cells)
    }
}

macro_rules! tables {
    ($($(#[$doc:meta])* $name:ident $kind:ident $field:ident: [$cell:ty; $n:literal];)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Table { $($kind,)+ }
        $($(#[$doc])* pub(crate) const $name: Buffer = Buffer { table: Table::$kind, from: 0 };)+
        pub(crate) struct Tables { $(pub(crate) $field: Box<[$cell]>,)+ }
        impl Default for Tables {
            fn default() -> Self { Self { $($field: vec![0; $n].into(),)+ } }
        }
        impl Tables {
            pub(crate) fn cells(&self, table: Table) -> Cells<'_> {
                match table { $(Table::$kind => Cell::view(&self.$field),)+ }
            }
            pub(crate) fn cells_mut(&mut self, table: Table) -> CellsMut<'_> {
                match table { $(Table::$kind => Cell::view_mut(&mut self.$field),)+ }
            }
        }
    };
}
tables! {
    // Text, menus and the picture.
    /// Lines the color window of conversations is open for.
    TALK_WINDOW TalkWindow talk_window: [u8; 0x10];
    /// Labels of the learned keywords.
    KEYWORD_LIST KeywordList keyword_list: [u16; 0x41];
    /// Bit planes of the combined tile being drawn.
    PLANES Planes planes: [u8; 0x20];
    /// For each sprite of an actor: its priority, and scenery to draw over it.
    PRIORITY Priority priority: [u16; 0x100];
    FOREGROUND Foreground foreground: [u16; 0x100];
    PHONE_LIST PhoneList phone_list: [u16; 0xa];
    /// Labels, objects and quantities of a menu.
    MENU_LABELS MenuLabels menu_labels: [u16; 0x42];
    MENU_OBJECTS MenuObjects menu_objects: [u16; 0x41];
    MENU_COUNTS MenuCounts menu_counts: [u16; 0x42];
    /// Like TALK_WINDOW, for the character screen.
    CHARACTER_WINDOW CharacterWindow character_window: [u8; 0xd];
    /// The text being drawn, one character a byte and a zero.
    TEXT Text text: [u8; 0x200];
    /// The layer of windows: 32 cells by 29.
    SCREEN Screen screen: [u16; 0x3a0];
    /// Tiles of the line so far: eight rows of two bit planes each.
    LINE Line line: [u8; 0x200];
    /// New rows and columns of the map, for both layers.
    MAP_ROWS MapRows map_rows: [u16; 0x40];
    MAP_COLUMNS MapColumns map_columns: [u16; 0x40];
    /// Sprites for the video chip: four bytes each, then two bits each.
    SPRITES Sprites sprites: [u8; 0x220];
    // A scene's map and the tiles made for it.
    /// The two background layers of a scene, BACK and FRONT.
    BACK MapCells map_cells: [u16; 0x3000];
    /// Combined tiles of a map: three layers each, use count and links of the
    /// hash table, and the stack of free numbers.
    TILE_FAR TileFar tile_far: [u16; 0x400];
    TILE_MIDDLE TileMiddle tile_middle: [u16; 0x400];
    TILE_NEAR TileNear tile_near: [u16; 0x400];
    TILE_NEXT TileNext tile_next: [u16; 0x400];
    TILE_LAST TileLast tile_last: [u16; 0x400];
    TILE_USES TileUses tile_uses: [u16; 0x400];
    TILE_FREE TileFree tile_free: [u16; 0x400];
    // Set-up lists of the Matrix and the films.
    /// Unpacked tiles on their way to video memory. Lists send more than
    /// they unpack, so what was there before matters.
    STAGE_TILES StageTiles stage_tiles: [u8; 0x6000];
    // Travel films, and the credits over one of them.
    /// Scroll positions of a film, line by line.
    FILM_LINES FilmLines film_lines: [u8; 0x800];
    CREDITS_PAGE CreditsPage credits_page: [u8; 0x800];
    CREDITS_FONT CreditsFont credits_font: [u8; 0x800];
    CREDITS_COLORS CreditsColors credits_colors: [u8; 0x400];
    CREDITS Credits credits: [u8; 0x1400];
    // The film over the city.
    /// Five pages of the city's map.
    CITY_PAGES CityPages city_pages: [u16; 0x1800];
    /// The widening opening.
    CITY_WINDOW CityWindow city_window: [u8; 0xe];
    // Scenery by depth, and what a scene is unpacked from.
    /// Groups of four cells point to their depths and tiles.
    GROUPS Groups groups: [u16; 0x600];
    DEPTHS Depths depths: [u16; 0x4800];
    /// A portrait, between the scenery's depths and its tiles.
    PORTRAIT Portrait portrait: [u8; 0x1770];
    LAYERED Layered layered: [u16; 0x2ee0];
    TILE_HEADS TileHeads tile_heads: [u16; 0x100];
    PALETTES Palettes palettes: [u16; 0x4a];
    /// Block numbers of the ground, with a border of two on each side.
    GROUND Ground ground: [u16; 0x800];
    /// The scene's unpacked description.
    MAP_SOURCE MapSource map_source: [u8; 0x1000];
    // The Matrix.
    /// Tiles for the characters, from space on, and for the gauges.
    MAZE_FONT MazeFont maze_font: [u16; 0xa0];
    /// "Found n IC", with the number written in.
    FOUND_MESSAGE FoundMessage found_message: [u8; 0x10];
    MAZE_LINES MazeLines maze_lines: [u8; 0xa];
    LETTERS Letters letters: [u16; 0x20];
    PATCHES Patches patches: [u16; 0x20];
    GAUGE_SIZE GaugeSize gauge_size: [u16; 1];
    HEALTH_GAUGE HealthGauge health_gauge: [u16; 0xe];
    STORAGE_GAUGE StorageGauge storage_gauge: [u16; 0xe];
    /// Sixteen mazes, and one more unpacked behind them.
    MAZES Mazes mazes: [u16; 0x4400];
    // Unpacked tiles, four to an entry, kept in order of use while a map is drawn.
    CACHE_NEXT CacheNext next: [u16; 0x40];
    CACHE_KEY CacheKey key: [u16; 0x40];
    CACHE CacheTiles tiles: [u8; 0x2000];
    // Colors and sprites of the Matrix and the films.
    STAGE_COLORS StageColors stage_colors: [u8; 0x200];
    STAGE_SPRITES StageSprites stage_sprites: [u8; 0x220];
}
pub(crate) const FRONT: Buffer = BACK.at(0x3000);
pub(crate) const SPRITES_HIGH: Buffer = SPRITES.at(0x200);
pub(crate) const STAGE_SPRITES_HIGH: Buffer = STAGE_SPRITES.at(0x200);
pub(crate) const GAUGE_TILES: Buffer = MAZE_FONT.at(0xc0);
/// The page of the city that is prepared last.
pub(crate) const CITY: Buffer = CITY_PAGES.at(0x2800);
impl Tables {
    /// A byte for a transfer.
    pub(crate) fn byte(&self, b: Buffer, i: u32) -> u8 {
        self.cells(b.table).byte(b.index(i)).unwrap_or(0)
    }
}
impl Table {
    /// The original looks past the end of three lists while it draws the map
    /// of a scene, and finds another list there. The pictures show the result.
    pub(crate) fn neighbor(self, i: usize) -> Option<(Table, usize)> {
        const TILES: [Table; 7] = [
            Table::TileFar,
            Table::TileMiddle,
            Table::TileNear,
            Table::TileNext,
            Table::TileLast,
            Table::TileUses,
            Table::TileFree,
        ];
        match self {
            // Cells right of or below the map.
            Table::MapCells => {
                let i = i.checked_sub(0x6000)?;
                Some((*TILES.get(i / 0x800)?, i % 0x800))
            }
            Table::Groups => Some((Table::Depths, i.checked_sub(0xc00)?)),
            // The link back from no tile.
            Table::TileLast if i == 0xffff => Some((Table::Layered, 0x5cc3)),
            _ => None,
        }
    }
}
