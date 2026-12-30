//! The stack of open windows, and lists to choose from. layout.rs draws the
//! text in them.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::scripts::dispatch::Service;
use crate::state::Field;
use crate::state::tables::{Buffer, TEXT};

#[derive(Clone, Copy, Debug)]
pub(crate) enum ListMode {
    Plain,
    Quantity,
    Hotkey,
    Preselected(u16),
}
/// Words that end in a zero: labels to choose from, or what goes with them.
#[derive(Clone, Copy)]
pub(crate) enum Words {
    Asset(Place),
    Table(Buffer),
    Field(fn(u32) -> Field),
}
impl From<Asset> for Words {
    fn from(asset: Asset) -> Self {
        Self::Asset(asset.into())
    }
}
impl From<Buffer> for Words {
    fn from(table: Buffer) -> Self {
        Self::Table(table)
    }
}
impl Words {
    fn get(self, g: &mut Game, i: u32) -> u16 {
        match self {
            Self::Asset(place) => g.data16(place + 2 * i),
            Self::Table(table) => table.word(g, 2 * i),
            Self::Field(field) => g.get(field(2 * i)),
        }
    }
}
/// How a label looks that is not just its text.
#[derive(Clone, Default)]
pub(crate) struct Style {
    pub bold: bool,
    /// Drawn in its place.
    pub text: Option<String>,
}
struct List {
    window: u16,
    x: u16,
    y: u16,
    rows: usize,
    labels: Vec<u16>,
    extra: Vec<u16>,
    styles: Vec<Style>,
    mode: ListMode,
}
impl List {
    fn paint(&self, g: &mut Game, top: usize) -> Result {
        let win = self.window as u32;
        let last_col = g.get(Field::Width(win)) - 3;
        let last_row = g.get(Field::Height(win)) - 3;
        for (row, &label) in self.labels.iter().skip(top).take(self.rows).enumerate() {
            g.position(self.window, self.x, self.y + row as u16);
            let style = self.styles.get(top + row).cloned().unwrap_or_default();
            if let (Some(text), Some(scripts)) = (style.text, &mut g.scripts) {
                scripts.text = Some(text.into_bytes())
            }
            g.bold = style.bold;
            let drawn = g.label(label);
            g.bold = false;
            drawn?;
            if matches!(self.mode, ListMode::Quantity | ListMode::Preselected(_))
                && self.extra[top + row] != 0
            {
                g.label(0x70bd)?;
                g.number(self.extra[top + row])?;
            }
        }
        if top + self.rows < self.labels.len() {
            g.position(self.window, last_col, last_row);
            g.label(0x70ba)?
        }
        if top > 0 {
            g.position(self.window, last_col, 0);
            g.label(0x70b7)?
        }
        Ok(())
    }
    fn marker(&self, g: &mut Game, row: usize, show: bool) -> Result {
        g.position(self.window, self.x.wrapping_sub(1), self.y + row as u16);
        g.label(if show { 0x70b4 } else { 0x70bd })
    }
}

impl Game<'_> {
    pub(crate) fn window(&mut self, x: u16, y: u16, w: u16, h: u16) -> Result<u16> {
        for (i, v) in [x, y, w, h, 0].into_iter().enumerate() {
            self.set(Field::Argument(i as u32 * 2), v)
        }
        self.open_window()
    }
    fn open_window(&mut self) -> Result<u16> {
        if self.hurry() {
            return self.at_once(|g| g.open_window());
        }
        let id = self.get(Field::TopWindow(0)).wrapping_add(2);
        if id >= 32 {
            // The original ignores the request, and the first argument stays as passed.
            return Ok(self.get(Field::Argument(0)));
        }
        let i = id as u32;
        let width = self.get(Field::Argument(4));
        let height = self.get(Field::Argument(6));
        let style = self.get(Field::Argument(8));
        let clamp = |v: u16, limit: u16| {
            if v.wrapping_sub(1) >= 0x8000 {
                1
            } else {
                v.min(limit)
            }
        };
        let x = clamp(self.get(Field::Argument(0)), 31u16.wrapping_sub(width));
        let y = clamp(self.get(Field::Argument(2)), 27u16.wrapping_sub(height));
        let cols = width.saturating_sub(2);
        let size = cols * height.saturating_sub(2);
        let mut tile = self.get(Field::FreeTile(0));
        if tile + size >= 0x2400 {
            tile = 0x2027
        }
        self.set(Field::TopWindow(0), id);
        self.set(Field::FreeTile(0), tile + size);
        let active = self.get(Field::ActiveWindow(i)).wrapping_sub(1);
        self.set(Field::ActiveWindow(i), active);
        for (a, value) in [
            (Field::Origin(i), 2 * (32 * y + x)),
            (Field::Width(i), width),
            (Field::Height(i), height),
            (Field::First(i), tile),
            (Field::Tile(i), tile),
            (Field::Size(i), size),
            (Field::TextCursor(i), tile),
            (Field::Pixel(i), 0),
            (Field::Margin(i), 0),
            (Field::RightMargin(i), cols * 8),
            (Field::TextStyle(i), 0),
            (Field::WindowExtra(i), 0),
            (Field::FrameStyle(i), style),
        ] {
            self.set(a, value)
        }
        self.set(Field::Argument(0), id);
        self.set(Field::Argument(2), y);
        self.clear_window(id)?;
        self.draw_frame(id as u32)?;
        self.show_windows()?;
        Ok(id)
    }
    pub(crate) fn close_window(&mut self, id: u16) -> Result {
        self.set(Field::Argument(0), id);
        self.set(Field::ActiveWindow(id as u32), 0);
        if self.get(Field::TopWindow(0)) == id {
            let mut i = id;
            while i > 0 && self.get(Field::ActiveWindow(i as u32 - 2)) == 0 {
                i -= 2
            }
            let tile = self.get(Field::First(i as u32));
            self.set(Field::FreeTile(0), tile);
            self.set(Field::TopWindow(0), i.wrapping_sub(2));
        }
        self.draw_windows()
    }
    pub(crate) fn clear_window(&mut self, id: u16) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.clear_window(id));
        }
        self.set(Field::Argument(0), id);
        let first = self.get(Field::First(id as u32));
        let size = self.get(Field::Size(id as u32));
        self.set(
            Field::ClearDest(0),
            first.wrapping_mul(8).wrapping_add(0x5000),
        );
        self.set(Field::ClearSize(0), size * 16);
        let dirty = self.get(Field::ClearTiles(0)).wrapping_add(1);
        self.set(Field::ClearTiles(0), dirty);
        self.wait_tiles(Field::ClearTiles(0))
    }
    pub(crate) fn position(&mut self, id: u16, x: u16, y: u16) {
        let i = id as u32;
        let cols = self.get(Field::Width(i)).wrapping_sub(2);
        let tile = self
            .get(Field::First(i))
            .wrapping_add(x)
            .wrapping_add(cols.wrapping_mul(y));
        self.set(Field::Argument(0), id);
        self.set(Field::Argument(2), x);
        self.set(Field::Argument(4), y);
        self.set(Field::TextCursor(i), tile);
        self.set(Field::Pixel(i), 0);
    }
    pub(crate) fn label(&mut self, v: u16) -> Result {
        self.set(Field::Argument(2), v);
        self.print_message()
    }
    pub(crate) fn number(&mut self, v: u16) -> Result {
        self.set(Field::Argument(2), v);
        self.print_number(false)
    }
    /// Print the second argument, a number, at the window's position. A
    /// long one has 32 bits, commas and a line end.
    pub(crate) fn print_number(&mut self, long: bool) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.print_number(long));
        }
        let low = self.get(Field::Argument(2)) as u32;
        let mut text = vec![];
        if long {
            let value = low | (self.get(Field::Argument(4)) as u32) << 16;
            let digits = value.to_string();
            for (i, c) in digits.bytes().enumerate() {
                text.push(c);
                let left = digits.len() - 1 - i;
                if left > 0 && left.is_multiple_of(3) {
                    text.push(b',')
                }
            }
            self.set(Field::Argument(2), (value % 10) as u16);
            self.set(Field::Argument(4), 0);
            text.extend([13, 0])
        } else {
            text.extend(low.to_string().bytes());
            // The digits are made from the right, then moved to the left.
            TEXT.set_word(self, 5, 0);
            let start = 5 - text.len() as u32;
            for (i, &c) in text.iter().enumerate() {
                TEXT.set(self, start + i as u32, c)
            }
            text.push(0)
        }
        for (i, &c) in text.iter().enumerate() {
            TEXT.set(self, i as u32, c)
        }
        // Long numbers are made by repeated subtraction.
        let steps = if long {
            text.iter().map(|c| (c & 15) as u64).sum()
        } else {
            0
        };
        self.drawing_time(400 * text.len() as u64 + 180 * steps)?;
        self.print()
    }
    pub(crate) fn with_menu_input<T>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let previous = std::mem::replace(&mut self.host.game_menu, true);
        let result = run(self);
        self.host.game_menu = previous;
        result
    }
    pub(crate) fn next_input(&mut self) -> Result<u16> {
        self.next_vblank()?;
        self.controller_edges()?;
        Ok(self.get(Field::Pressed(0)))
    }
    pub(crate) fn dismiss(&mut self) -> Result {
        self.with_menu_input(|g| {
            while g.next_input()? & 0xe0c0 == 0 {}
            Ok(())
        })
    }
    pub(crate) fn choose(
        &mut self,
        win: u16,
        labels: impl Into<Words>,
        rows: u16,
        counts: Option<Buffer>,
    ) -> Result<u16> {
        let mode = if counts.is_some() {
            ListMode::Quantity
        } else {
            ListMode::Plain
        };
        let place = (win, 1, 0);
        self.list(mode, place, labels.into(), rows, counts.map(Words::Table))
    }
    // Select backs out. Shoulder buttons page except on
    // action lists, whose parallel array contains direct button bindings.
    pub(crate) fn list(
        &mut self,
        mode: ListMode,
        place: (u16, u16, u16),
        labels: Words,
        rows: u16,
        extra: Option<Words>,
    ) -> Result<u16> {
        self.styled_list(mode, place, labels, rows, extra, vec![])
    }
    /// A list with styles for its first labels.
    pub(crate) fn styled_list(
        &mut self,
        mode: ListMode,
        place: (u16, u16, u16),
        labels: Words,
        rows: u16,
        extra: Option<Words>,
        styles: Vec<Style>,
    ) -> Result<u16> {
        self.with_menu_input(|g| g.choose_row(mode, place, labels, rows, extra, styles))
    }
    fn choose_row(
        &mut self,
        mode: ListMode,
        // Window, column and row.
        (win, x, y): (u16, u16, u16),
        labels: Words,
        rows: u16,
        extra: Option<Words>,
        styles: Vec<Style>,
    ) -> Result<u16> {
        for (i, v) in [win, x, y, rows].into_iter().enumerate() {
            self.set(Field::Argument(i as u32 * 2), v)
        }
        // Three more arguments, and reading all of them back.
        self.devices.elapse(48 + 104);
        let mut list = List {
            window: win,
            x,
            y,
            rows: rows as usize,
            labels: vec![],
            extra: vec![],
            styles,
            mode,
        };
        for i in 0..=255 {
            let label = labels.get(self, i);
            if label == 0 {
                break;
            }
            list.labels.push(label);
            list.extra.push(match extra {
                Some(extra) => extra.get(self, i),
                None => 0,
            });
        }
        let mut selected = if let ListMode::Preselected(index) = mode {
            index as usize
        } else {
            0
        };
        selected = selected.min(list.labels.len().saturating_sub(1));
        let mut top = 0;
        let mut repeat = 0;
        let mut hot = false;
        list.paint(self, top)?;
        list.marker(self, selected - top, true)?;
        let choice = loop {
            let edge = self.next_input()?;
            let held = self.get(Field::Held(0));
            repeat = if held & 0xc00 == 0 {
                0
            } else {
                (repeat + 1).min(20)
            };
            let nav = if repeat >= 20 { held } else { edge };
            if edge & 0x2000 != 0 {
                break None;
            }
            if edge & 0xd0c0 != 0 {
                break Some(selected);
            }
            let target = if nav & 0x400 != 0 {
                selected + 1
            } else if nav & 0x800 != 0 {
                selected.saturating_sub(1)
            } else if matches!(mode, ListMode::Hotkey) {
                selected
            } else if edge & 0x20 != 0 && top > 0 {
                top - list.rows
            } else if edge & 0x10 != 0 {
                top + list.rows
            } else {
                selected
            };
            if target != selected && target < list.labels.len() {
                if target < top || target >= top + list.rows {
                    top = if target < top {
                        top.saturating_sub(list.rows)
                    } else {
                        top + list.rows
                    };
                    self.clear_window(list.window)?;
                    list.paint(self, top)?;
                } else {
                    list.marker(self, selected - top, false)?
                }
                selected = target;
                list.marker(self, selected - top, true)?;
            }
            // Direct bindings are tested after any cursor movement.
            if matches!(mode, ListMode::Hotkey)
                && let Some(i) = list.extra.iter().position(|v| edge & v != 0)
            {
                list.marker(self, selected - top, false)?;
                hot = true;
                break Some(i);
            }
        };
        if !hot {
            list.marker(self, selected - top, false)?;
        }
        if choice.is_some() {
            self.sound_effect(0x4c, 0x40, 0xffff, 3)?;
        }
        let result = choice.map_or(0xffff, |i| i as u16);
        self.set(Field::Argument(0), result);
        self.controller_edges()?;
        Ok(result)
    }
    pub(crate) fn window_call(&mut self, entry: Service) -> Result {
        match entry {
            Service::OpenWindow => {
                self.open_window()?;
            }
            Service::CloseWindow => {
                let id = self.get(Field::Argument(0));
                self.close_window(id)?
            }
            Service::ClearWindow => {
                let id = self.get(Field::Argument(0));
                self.clear_window(id)?
            }
            Service::WaitForButton => self.dismiss()?,
            _ => unreachable!(),
        }
        Ok(())
    }
}
