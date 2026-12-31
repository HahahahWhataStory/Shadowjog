//! The port's own menus: settings with F1, shaders with F3 and the way out with
//! Escape. The host draws them over the picture and stops the game meanwhile, so they open anywhere
//! and the game does not know about them.
use crate::assets::{Asset, Assets};
use crate::devices::picture::HEIGHT;

pub const ROWS: usize = 14;
const INK: [u8; 4] = [255, 255, 255, 255];
const FAINT: [u8; 4] = [140, 140, 180, 255];
const PAPER: [u8; 4] = [0, 0, 41, 255];
const EDGE: [u8; 4] = [82, 82, 255, 255];
const LINE: usize = 9;
const BORDER: usize = 3;
const TOP: usize = BORDER + 5;
const WIDTH: usize = 208;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Settings,
    Enhancements,
    BugFixes,
    Keyboard,
    Gamepad,
    Mouse,
    Shaders,
    Exit,
    Report,
}
pub struct Menu {
    pub page: Page,
    pub row: usize,
    /// The result of the last choice, in place of the help.
    pub note: String,
}

impl Menu {
    /// Leave space before the gamepad controls, keyboard and mouse controls,
    /// and Back. The gaps are outside the clickable rows.
    fn row_y(&self, row: usize) -> usize {
        let gaps = match self.page {
            Page::Settings => [4, 8, 11].partition_point(|&start| start <= row),
            _ => 0,
        };
        TOP + LINE * (row + 2) + 5 * gaps
    }

    fn height(&self, shown: usize) -> usize {
        self.row_y(shown) + 2 * LINE + TOP
    }
}
/// The letters of the original.
pub struct Font {
    letters: Vec<[u8; 8]>,
    widths: Vec<u8>,
}
impl Font {
    pub fn new(rom: Assets) -> Self {
        let letter = |i: usize| *rom.at(Asset::Letters + 8 * i).first_chunk().unwrap();
        Self {
            letters: (0..128).map(letter).collect(),
            widths: rom.at(Asset::LetterWidths)[..128].to_vec(),
        }
    }
    /// Lines that fit into a menu. Long words, such as paths, are cut.
    pub fn wrap(&self, text: &str) -> Vec<String> {
        const SPACE: usize = WIDTH - 2 * BORDER - 7 - 9;
        let mut lines = vec![];
        for text in text.lines() {
            let mut line = String::new();
            for word in text.replace('\t', " ").split_inclusive(' ') {
                if !line.is_empty() && self.width(&line) + self.width(word.trim_end()) > SPACE {
                    lines.push(std::mem::take(&mut line))
                }
                for c in word.chars() {
                    line.push(c);
                    if c != ' ' && self.width(&line) > SPACE {
                        line.pop();
                        lines.push(std::mem::replace(&mut line, c.into()))
                    }
                }
            }
            lines.push(line)
        }
        lines
    }
    fn width(&self, text: &str) -> usize {
        let known = text.bytes().filter(u8::is_ascii);
        known.map(|c| self.widths[c as usize] as usize).sum()
    }
}
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}
impl Image {
    fn fill(&mut self, inset: usize, color: [u8; 4]) {
        for y in inset..self.height - inset {
            self.pixels[y * self.width..][inset..self.width - inset].fill(color)
        }
    }
    /// Text that is too long ends at the border.
    pub(crate) fn write(
        &mut self,
        font: &Font,
        mut x: usize,
        y: usize,
        text: &str,
        color: [u8; 4],
    ) {
        for c in text.bytes().filter(u8::is_ascii) {
            let width = font.widths[c as usize] as usize;
            if x + width > self.width - BORDER {
                return;
            }
            for (row, bits) in font.letters[c as usize].iter().enumerate() {
                for i in (0..width).filter(|i| bits >> (width - 1 - i) & 1 != 0) {
                    self.pixels[(y + row) * self.width + x + i] = color
                }
            }
            x += width
        }
    }
}
/// Invert the centered overlay viewport, including the integer zoom on GPU.
pub fn hit(
    (w, h): (usize, usize),
    mouse: Option<(f32, f32)>,
    wide: bool,
    gpu: bool,
    count: usize,
    menu: &Menu,
) -> Option<usize> {
    let (mx, my) = mouse?;
    let shown = count.min(ROWS);
    let height = menu.height(shown);
    let (w, h) = (w as f32, h as f32);
    let columns = crate::devices::picture::display_width(wide);
    let mut scale = (w / columns).min(h / HEIGHT as f32);
    if scale <= 0. {
        return None;
    }
    if gpu {
        scale = scale
            .floor()
            .max(1.)
            .min(w / WIDTH as f32)
            .min(h / height as f32)
    }
    let x = (mx - ((w - WIDTH as f32 * scale) / 2.).floor()) / scale;
    let y = (my - ((h - height as f32 * scale) / 2.).floor()) / scale;
    if !(0.0..WIDTH as f32).contains(&x) || y < 0. {
        return None;
    }
    let i = (0..shown).find(|&i| {
        let top = menu.row_y(i);
        (top..top + LINE).contains(&(y as usize))
    })?;
    Some((menu.row + 1).saturating_sub(ROWS) + i)
}

/// Rows have a name and a value. Of a long list, only a part is shown.
pub fn paint(font: &Font, menu: &Menu, rows: &[(String, String)], note: &str) -> Image {
    let chosen = menu.row;
    let first = (chosen + 1).saturating_sub(ROWS);
    let shown = rows.len().min(ROWS);
    let height = menu.height(shown);
    debug_assert!(height <= HEIGHT);
    let mut image = Image {
        width: WIDTH,
        height,
        pixels: vec![EDGE; WIDTH * height],
    };
    image.fill(1, INK);
    image.fill(2, EDGE);
    image.fill(BORDER, PAPER);
    let left = BORDER + 7;
    image.write(font, left, TOP, menu.page.title(), FAINT);
    if rows.len() > ROWS {
        let place = format!("{}/{}", chosen + 1, rows.len());
        let x = WIDTH - left - font.width(&place);
        image.write(font, x, TOP, &place, FAINT)
    }
    for (i, (name, value)) in rows.iter().enumerate().skip(first).take(ROWS) {
        let y = menu.row_y(i - first);
        if i == chosen {
            for x in 0..4 {
                for dy in x..7 - x {
                    image.pixels[(y + dy) * WIDTH + left + x] = INK
                }
            }
        }
        image.write(font, left + 9, y, name, INK);
        let x = WIDTH - left - font.width(value);
        image.write(font, x, y, value, INK)
    }
    image.write(font, left, menu.row_y(shown) + LINE, note, FAINT);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_clicks_skip_the_gaps() {
        let menu = Menu {
            page: Page::Settings,
            row: 0,
            note: String::new(),
        };
        let top = (HEIGHT - menu.height(12)) / 2;
        let click = |y: usize| {
            hit(
                (256, HEIGHT),
                Some((128., (top + y) as f32)),
                false,
                true,
                12,
                &menu,
            )
        };
        for i in 0..12 {
            assert_eq!(click(menu.row_y(i) + LINE / 2), Some(i));
        }
        for i in [4, 8, 11] {
            assert_eq!(click(menu.row_y(i) - 1), None);
        }
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn long_messages_wrap() {
        let font = Font::new(crate::test_assets());
        let path = "W".repeat(99);
        let text = format!("{path}.lua:3: 'end' expected near the end of the file\nsecond");
        let lines = font.wrap(&text);
        assert!(lines.len() > 4 && lines.last().unwrap() == "second");
        assert_eq!(lines.concat(), text.replace('\n', ""));
        for line in lines {
            assert!(font.width(line.trim_end()) <= WIDTH - 2 * BORDER - 16)
        }
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn long_lists_and_long_names_fit() {
        let font = Font::new(crate::test_assets());
        let rows = vec![("W".repeat(99), "on".into()); 40];
        for chosen in [0, 20, 39] {
            let menu = Menu {
                page: Page::Shaders,
                row: chosen,
                note: String::new(),
            };
            let image = paint(&font, &menu, &rows, &"m".repeat(99));
            assert_eq!(image.pixels.len(), image.width * image.height);
            assert!(image.height <= HEIGHT);
            // The border is whole.
            let edge = |x: usize| (0..image.height).all(|y| image.pixels[y * WIDTH + x] == EDGE);
            assert!(edge(0) && edge(WIDTH - 1))
        }
    }
}
