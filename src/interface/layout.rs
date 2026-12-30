//! Text layout inside windows, and the window frames and health bar drawn over
//! the scene. Glyphs are made one line at a time and sent to the tiles a window owns.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::assets::text;
use crate::state::tables::{LINE, SCREEN, TEXT};
use crate::state::{Attribute, Field, Ref};

// Drawing state shared with the glyph routine, in WORK.
const LEFT: Field = Field::Work2(0);
const DONE: Field = Field::Work3(0);
const LOOK: Field = Field::Work4(0);
const SHIFT: Field = Field::Work7(0);
const BOLD: u8 = 8;
const CAPITALS: u8 = 0x80;

impl Game<'_> {
    /// Draw the compressed text of the second argument in the window of the first.
    pub(crate) fn print_message(&mut self) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.print_message());
        }
        let id = self.get(Field::Argument(2));
        let text = self.message_text(id)?;
        for (i, &c) in text.iter().chain(&[0]).enumerate() {
            TEXT.set(self, i as u32, c)
        }
        self.print()
    }
    /// The characters of a text, or what a script or mod puts in its place.
    fn message_text(&mut self, id: u16) -> Result<Vec<u8>> {
        if let Some(text) = self.scripts.as_mut().and_then(|s| s.replacement(id)) {
            return Ok(text);
        }
        let (text, bytes, left) = text::decode_stream(self.rom, id);
        // The original keeps its place in the code.
        self.devices.elapse(48);
        self.drawing_time((bytes * 8 - left) * 343 + bytes * 123 + text.len() as u64 * 184)?;
        Ok(text)
    }
    /// The width of a text in pixels.
    pub(crate) fn text_width(&mut self, id: u16) -> Result<u16> {
        if self.hurry() {
            return self.at_once(|g| g.text_width(id));
        }
        let text = self.message_text(id)?;
        self.drawing_time(330 + 94 * text.len() as u64)?;
        Ok(text.iter().map(|&c| self.letter_width(c)).sum())
    }
    pub(crate) fn letter_width(&self, c: u8) -> u16 {
        self.rom.at(Asset::LetterWidths + c as usize)[0] as u16
    }

    /// Draw the text in `TEXT`, breaking lines between words. The
    /// line in progress goes out when it is full and at the end.
    pub(crate) fn print(&mut self) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.print());
        }
        let win = self.get(Field::Argument(0)) as u32;
        self.begin_line(win);
        let bold = if self.bold { BOLD } else { 0 };
        let style = self.get(Field::TextStyle(win));
        self.set(LOOK, style | bold as u16);
        self.set(DONE, 0);
        // Keep what is already in a tile that is half used.
        self.send_tiles(Field::FetchTile(0))?;
        let shift = self.get(Field::Pixel(win));
        self.set(SHIFT, shift);
        let used = !((0xff >> shift) * 0x101);
        for i in (0..16).step_by(2) {
            let v = LINE.word(self, i);
            LINE.set_word(self, i, v & used)
        }
        self.drawing_time(4900)?;
        let mut at = 0;
        'words: loop {
            self.drawing_time(500)?;
            let mut width = self.word_width(at);
            if width == 0 {
                width = 5
            }
            if width >= self.get(LEFT) {
                self.next_line(win)?;
                if TEXT.get(self, at) == b' ' {
                    at += 1;
                    continue;
                }
            }
            let mut first = true;
            loop {
                let mut c = TEXT.get(self, at);
                if c == 0 {
                    break 'words;
                }
                let space = c == b' ';
                if !space || first {
                    let look = self.low(LOOK);
                    if look & CAPITALS != 0 {
                        c = c.to_ascii_uppercase()
                    }
                    self.draw_glyph(c)?;
                    at += 1
                }
                if space {
                    let look = self.low(LOOK);
                    self.set_low(LOOK, look & !BOLD | bold);
                    break;
                }
                first = false
            }
        }
        if self.finish_line() {
            let tiles = self.get(DONE) >> 4;
            let cursor = self.get(Field::TextCursor(win)).wrapping_add(tiles);
            self.set(Field::TextCursor(win), cursor);
            let shift = self.get(SHIFT);
            self.set(Field::Pixel(win), shift);
            self.send_tiles(Field::SendLine(0))?
        }
        Ok(())
    }
    /// The pixels up to the next space. A bar makes the rest of the word bold.
    fn word_width(&mut self, mut at: u32) -> u16 {
        let mut look = self.low(LOOK);
        let mut width = 0u8;
        loop {
            match TEXT.get(self, at) {
                0 | b' ' => break,
                b'|' => {
                    look |= BOLD;
                    self.set_low(LOOK, look);
                    TEXT.set(self, at, 0x1a)
                }
                c => {
                    let bold = u8::from(look & BOLD != 0);
                    width = width.wrapping_add(self.letter_width(c) as u8 + bold);
                    at += 1
                }
            }
        }
        width as u16
    }
    /// Move right to the margin and measure the space left.
    fn begin_line(&mut self, win: u32) {
        let cols = self.get(Field::Width(win)).wrapping_sub(2);
        let first = self.get(Field::First(win));
        let mut tile = self.get(Field::TextCursor(win));
        let mut pixel = self.get(Field::Pixel(win));
        let column = |tile: u16| {
            tile.wrapping_sub(first)
                .checked_rem(cols & 255)
                .unwrap_or(0)
        };
        let short = self
            .get(Field::Margin(win))
            .saturating_sub(column(tile) * 8 + pixel);
        if short > 0 {
            pixel += short & 7;
            tile = tile.wrapping_add(short / 8 + pixel / 8);
            pixel &= 7;
            self.set(Field::TextCursor(win), tile);
            self.set(Field::Pixel(win), pixel)
        }
        self.set(
            Field::LineDest(0),
            tile.wrapping_mul(8).wrapping_add(0x5000),
        );
        let left = cols.wrapping_mul(8).wrapping_sub(column(tile) * 8 + pixel);
        self.set(LEFT, left)
    }
    fn next_line(&mut self, win: u32) -> Result {
        if self.finish_line() {
            self.set(DONE, 0);
            self.send_tiles(Field::SendLine(0))?
        }
        self.drawing_time(4200)?;
        // After the last row comes the first.
        let cols = self.get(Field::Width(win)).wrapping_sub(2) & 255;
        let first = self.get(Field::First(win));
        let row = self
            .get(Field::TextCursor(win))
            .wrapping_sub(first)
            .checked_div(cols)
            .unwrap_or(0) as u8;
        let last = (self.get(Field::Height(win)) as u8).wrapping_sub(4);
        let row = if last >= row { row.wrapping_add(1) } else { 0 };
        self.set(
            Field::TextCursor(win),
            first.wrapping_add(row as u16 * cols),
        );
        self.set(Field::Pixel(win), 0);
        self.begin_line(win);
        let shift = self.get(Field::Pixel(win));
        self.set(SHIFT, shift);
        for i in (0..16).step_by(2) {
            LINE.set_word(self, i, !((0xff >> shift) * 0x101))
        }
        Ok(())
    }
    /// Fill the rest of the last tile and say how much to send. False
    /// if nothing was drawn.
    fn finish_line(&mut self) -> bool {
        let mut done = self.get(DONE);
        let shift = self.get(SHIFT);
        if done | shift == 0 {
            return false;
        }
        if shift != 0 {
            for i in (0..16).step_by(2) {
                let p = done as u32 + i;
                let v = LINE.word(self, p);
                LINE.set_word(self, p, v | ((0xff >> shift) * 0x101))
            }
            done += 16;
            self.set(DONE, done)
        }
        self.set(Field::LineSize(0), done);
        true
    }
    /// Ask the next frame for a transfer and wait until it is done.
    fn send_tiles(&mut self, flag: Field) -> Result {
        let count = self.get(flag).wrapping_add(1);
        self.set(flag, count);
        self.wait_tiles(flag)
    }

    /// Draw the screen's frame, the health bar and all open windows.
    pub(crate) fn draw_windows(&mut self) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.draw_windows());
        }
        self.draw_backdrop()?;
        let top = self.get(Field::TopWindow(0));
        if top < 0x8000 {
            for win in (0..=top as u32).step_by(2) {
                if win >= self.get(Field::FirstWindow(0)) as u32
                    && self.get(Field::ActiveWindow(win)) != 0
                {
                    self.draw_frame(win)?
                }
            }
        }
        self.show_windows()
    }
    pub(crate) fn show_windows(&mut self) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.show_windows());
        }
        self.send_tiles(Field::SendWindows(0))
    }
    /// Hide the open windows until `uncover_windows`.
    pub(crate) fn cover_windows(&mut self) -> Result {
        if self.hurry() {
            return self.at_once(|g| g.cover_windows());
        }
        self.draw_backdrop()?;
        self.show_windows()?;
        let top = self.get(Field::TopWindow(0));
        self.set(Field::FirstWindow(0), top.wrapping_add(1));
        Ok(())
    }
    pub(crate) fn uncover_windows(&mut self) -> Result {
        self.set(Field::FirstWindow(0), 0);
        self.draw_windows()
    }
    pub(crate) fn draw_backdrop(&mut self) -> Result {
        let block = self.place(Ref::Backdrop);
        self.devices.elapse(8);
        self.unpack(block, SCREEN, None)?;
        self.rebase_tiles()?;
        self.draw_health()
    }
    /// A window's border, and its own tiles inside.
    pub(crate) fn draw_frame(&mut self, win: u32) -> Result {
        let cols = self.get(Field::Width(win)).wrapping_sub(2);
        let rows = self.get(Field::Height(win)).wrapping_sub(2);
        let style = self.get(Field::FrameStyle(win));
        let first = self.get(Field::First(win));
        let size = self.get(Field::Size(win));
        let mut tile = self.get(Field::Tile(win));
        let mut row = self.get(Field::Origin(win)) as u32;
        for y in 0..rows + 2 {
            let (left, middle, right) = match y {
                0 => (0x2001, Some(0x2002), 0x6001),
                y if y <= rows => (0x2003, None, 0x6003),
                _ => (0xa001, Some(0xa002), 0xe001),
            };
            SCREEN.set_word(self, row, left | style);
            for x in 0..cols {
                let v = match middle {
                    Some(v) => v | style,
                    None => (tile | style).wrapping_add(x),
                };
                SCREEN.set_word(self, row + 2 + 2 * x as u32, v)
            }
            SCREEN.set_word(self, row + 2 + 2 * cols as u32, right | style);
            if middle.is_none() {
                tile = tile.wrapping_add(cols);
                if tile.wrapping_sub(first) >= size {
                    tile = first
                }
            }
            row += 64;
            self.drawing_time(632 + 172 * cols as u64)?
        }
        Ok(())
    }
    /// The leader's health at the top of the screen. Ten cells of 20
    /// points each, ending at the right with the most the leader can have.
    fn draw_health(&mut self) -> Result {
        if self.get(Field::SceneReady(0)) == 0 || self.get(Field::PartyLast(0)) >= 0x8000 {
            return Ok(());
        }
        const TOP: u32 = 0x66;
        let most = self.attribute(Attribute::MaxHealth) as u16;
        let leader = self.rom.object_record(0x08b2);
        let health = leader.quantity(self) as u16;
        let (full, part) = (most / 20, most % 20);
        let mut column = |x: u32, cells: [u16; 3]| {
            for (y, cell) in cells.into_iter().enumerate() {
                SCREEN.set_word(self, TOP + 64 * y as u32 + 2 * x, cell)
            }
        };
        column(11, [0x6c04, 0x6c07, 0xec04]);
        for i in 0..full.max(1) as u32 {
            column(10 - i, [0x2c05, 0x2c10, 0xac05])
        }
        let end = 10 - full.max(1) as u32;
        column(
            end,
            if part != 0 {
                [0x2c06, 0x2c15, 0xac06]
            } else {
                [0x2c04, 0x2c07, 0xac04]
            },
        );
        // Empty cells from the right, then the one the health ends in.
        let points = health + 19 - if part != 0 { 10 } else { 0 };
        let empty = full.saturating_sub(points / 20) as u32;
        let bar = TOP + 64;
        for i in 0..empty {
            SCREEN.set_word(self, bar + 2 * (10 - i), 0x2c08)
        }
        let step = if part != 0 && health < 11 {
            Some(points % 20 + 11)
        } else if part == 0 && health == 0 {
            None
        } else {
            Some(points % 20)
        };
        if let Some(step) = step {
            let cell = self.rom.u16(Asset::HealthBar + 2 * step as usize);
            SCREEN.set_word(self, bar + 2 * (10 - empty), cell)
        }
        self.drawing_time(1000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Settings;

    /// Windows and texts drawn at once leave the same tiles and take no time.
    #[test]
    #[ignore = "needs ROM assets"]
    fn instant_text_looks_the_same() {
        let draw = |instant_text: bool| {
            let mut g = crate::test_game(usize::MAX);
            g.host.settings = Settings {
                instant_text,
                ..Default::default()
            };
            g.init_engine().unwrap();
            g.set_low(Field::Brightness(0), 15);
            let mut memories = vec![];
            let mut time = 0;
            for i in 0..12 {
                let start = g.devices.now();
                let large = g.window(1, 1, 30, 13).unwrap();
                for line in 0..3 {
                    let id = g.rom.u16(Asset::Messages + 2 * (3 * i + line));
                    g.position(large, line as u16, 3 * line as u16);
                    g.label(id).unwrap()
                }
                let small = g.window(5, 14, 20, 8).unwrap();
                g.position(small, 1, 1);
                g.number(1234 + i as u16).unwrap();
                if i % 3 == 0 {
                    g.clear_window(large).unwrap()
                }
                time += g.devices.now() - start;
                for _ in 0..3 {
                    g.next_vblank().unwrap()
                }
                memories.push(g.devices.picture().memory.clone());
                g.close_window(small).unwrap();
                g.close_window(large).unwrap()
            }
            (memories, time)
        };
        let [(slow, time), (fast, none)] = [false, true].map(draw);
        // Setting the arguments of the calls still takes a little.
        assert!(time > 20_000_000 && none < 100_000, "{time}, {none}");
        for (i, (a, b)) in slow.iter().zip(&fast).enumerate() {
            assert!(a.iter().any(|&v| v != 0) && a == b, "window {i}")
        }
    }
}
