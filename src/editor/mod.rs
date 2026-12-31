//! F8 edits the two visual layers while the engine is paused between ticks.
pub(crate) mod studio;
use crate::Game;
use crate::Result;
use crate::assets::levels::{BORDER, LAYER, PADDED};
use crate::assets::patches::Document;
use crate::devices::picture::Picture;
use crate::devices::video;
use crate::render::overlay::{Font, Image};
use crate::render::wide::{COLUMNS, ROWS};
use minifb::{Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};

const W: usize = PADDED * 8;
const H: usize = ROWS * 8;
const TOP: usize = 40;
const HEIGHT: usize = H + TOP + 48;
const CYAN: u32 = 0x5ce8e2;
const GOLD: u32 = 0xffcb66;
type Point = [usize; 2];

#[derive(Clone, Copy, PartialEq)]
enum Layer {
    Both,
    Front,
    Back,
}
impl Layer {
    fn includes(self, l: usize) -> bool {
        self == Self::Both || (self == Self::Front) == (l == 0)
    }
    fn name(self) -> &'static str {
        match self {
            Self::Both => "Both",
            Self::Front => "Layer 1",
            Self::Back => "Layer 2",
        }
    }
}

fn index([x, y]: Point, l: usize) -> usize {
    l * LAYER + x * ROWS + y
}

// minifb 0.28 on Windows does not map either Alt scan code.
fn alt_down(window: &mut Window) -> bool {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetKeyState(key: i32) -> i16;
        }
        // SAFETY: VK_MENU queries the current thread's Alt state.
        window.is_active() && unsafe { GetKeyState(0x12) < 0 }
    }
    #[cfg(not(windows))]
    {
        window.is_key_down(Key::LeftAlt) || window.is_key_down(Key::RightAlt)
    }
}

struct Brush {
    source: Option<Point>,
    size: Point,
    // A hole leaves the destination alone. A sampled zero clears it.
    tiles: Vec<Option<[u16; 2]>>,
}
impl Brush {
    fn sample(map: &[u16], a: Point, b: Point) -> Self {
        let size = [a[0].abs_diff(b[0]) + 1, a[1].abs_diff(b[1]) + 1];
        let mut tiles = Vec::new();
        for y in a[1].min(b[1])..=a[1].max(b[1]) {
            for x in a[0].min(b[0])..=a[0].max(b[0]) {
                tiles.push(Some([0, 1].map(|l| map[index([x, y], l)])));
            }
        }
        Self {
            source: Some([a[0].min(b[0]), a[1].min(b[1])]),
            tiles,
            size,
        }
    }
    fn cells(&self) -> impl Iterator<Item = (Point, [u16; 2])> + '_ {
        let w = self.size[0];
        self.tiles
            .iter()
            .enumerate()
            .filter_map(move |(i, t)| Some(([i % w, i / w], (*t)?)))
    }
    fn at(&self, [cx, cy]: Point, [x, y]: Point) -> Option<[u16; 2]> {
        let x = x.checked_sub(cx)?;
        let y = y.checked_sub(cy)?;
        if x >= self.size[0] || y >= self.size[1] {
            return None;
        }
        self.tiles[y * self.size[0] + x]
    }
    fn flip(&mut self, horizontal: bool) {
        let [w, h] = self.size;
        if horizontal {
            for row in self.tiles.chunks_mut(w) {
                row.reverse()
            }
        } else {
            for y in 0..h / 2 {
                for x in 0..w {
                    self.tiles.swap(y * w + x, (h - 1 - y) * w + x)
                }
            }
        }
        for word in self.tiles.iter_mut().flatten().flatten() {
            if *word != 0 {
                *word ^= if horizontal { 0x4000 } else { 0x8000 }
            }
        }
    }
}

struct Canvas {
    map: Vec<u16>,
    layer: Layer,
    brush: Option<Brush>,
    undo: Vec<Vec<u16>>,
    redo: Vec<Vec<u16>>,
    origin: Point,
    zoom: usize,
    grid: bool,
    solo: bool,
    start: Option<Point>,
    selecting: bool,
    cursor: Option<Point>,
    keyboard: Option<Point>,
    mouse_at: Option<(f32, f32)>,
    note: String,
    confirm: bool,
    picker: Option<u16>,
}
impl Canvas {
    fn new(map: &[u16]) -> Self {
        Self {
            map: map.to_vec(),
            layer: Layer::Both,
            brush: None,
            undo: vec![],
            redo: vec![],
            origin: [0, 0],
            zoom: 1,
            grid: false,
            solo: false,
            start: None,
            selecting: false,
            cursor: None,
            keyboard: None,
            mouse_at: None,
            note: "Right-drag a rectangle or Alt right-click individual tiles".into(),
            confirm: false,
            picker: None,
        }
    }
    fn pan(&mut self, dx: isize, dy: isize) {
        for (i, d) in [dx, dy].into_iter().enumerate() {
            let n = [PADDED, ROWS][i];
            self.origin[i] = self.origin[i]
                .saturating_add_signed(d)
                .min(n - n / self.zoom);
        }
    }
    fn zoom_to(&mut self, z: usize) {
        let anchor = self.cursor.unwrap_or([
            self.origin[0] + PADDED / 2 / self.zoom,
            self.origin[1] + ROWS / 2 / self.zoom,
        ]);
        for (o, a) in self.origin.iter_mut().zip(anchor) {
            *o = a.saturating_sub(a.saturating_sub(*o) * self.zoom / z)
        }
        self.zoom = z;
        self.pan(0, 0)
    }
    fn checkpoint(&mut self) {
        if self.undo.len() == 128 {
            self.undo.remove(0);
        }
        self.undo.push(self.map.clone());
        self.redo.clear();
        self.note.clear();
    }
    fn paint(&mut self, [x, y]: Point) {
        let Some(brush) = &self.brush else { return };
        for ([dx, dy], pair) in brush.cells() {
            let px = x + dx;
            let py = y + dy;
            if px < PADDED && py < ROWS {
                for l in 0..2 {
                    if self.layer.includes(l) {
                        self.map[index([px, py], l)] = pair[l]
                    }
                }
            }
        }
    }
    fn toggle_tile(&mut self, p: Point) {
        let mut cells = Vec::new();
        let mut removed = false;
        if let Some(b) = &self.brush
            && let Some([sx, sy]) = b.source
        {
            for ([x, y], pair) in b.cells() {
                let pos = [sx + x, sy + y];
                if pos == p {
                    removed = true
                } else {
                    cells.push((pos, pair))
                }
            }
        }
        if !removed {
            cells.push((p, [0, 1].map(|l| self.map[index(p, l)])));
        }
        self.note = format!("{} tiles selected", cells.len());
        if cells.is_empty() {
            self.brush = None;
            return;
        }
        let origin = [0, 1].map(|i| cells.iter().map(|(pos, _)| pos[i]).min().unwrap());
        let size = [0, 1].map(|i| {
            cells
                .iter()
                .map(|(pos, _)| pos[i] - origin[i] + 1)
                .max()
                .unwrap()
        });
        let mut tiles = vec![None; size[0] * size[1]];
        for ([x, y], pair) in cells {
            tiles[(y - origin[1]) * size[0] + (x - origin[0])] = Some(pair);
        }
        self.brush = Some(Brush {
            source: Some(origin),
            size,
            tiles,
        });
    }
    fn mouse(&mut self, window: &Window) {
        let pos = window.get_unscaled_mouse_pos(MouseMode::Discard);
        if pos != self.mouse_at
            || window.get_mouse_down(MouseButton::Left)
            || window.get_mouse_down(MouseButton::Right)
        {
            self.keyboard = None;
            self.mouse_at = pos;
        }
        if self.picker.is_none() && self.keyboard.is_some() {
            self.cursor = self.keyboard;
            return;
        }
        self.cursor = pos.and_then(|(mx, my)| {
            let (w, h) = window.get_size();
            let x = mx as usize * W / w.max(1);
            let y = my as usize * HEIGHT / h.max(1);
            if !(TOP..TOP + H).contains(&y) || x >= W {
                return None;
            }
            if self.picker.is_some() {
                let left = (W - H) / 2;
                return (left..left + H)
                    .contains(&x)
                    .then(|| [(x - left) / 16, (y - TOP) / 16]);
            }
            let x = self.origin[0] + x / (8 * self.zoom);
            let y = self.origin[1] + (y - TOP) / (8 * self.zoom);
            (x < PADDED && y < ROWS).then_some([x, y])
        });
    }
    fn keys(&mut self, window: &Window, doc: &mut Document) -> bool {
        let hit = |k| window.is_key_pressed(k, KeyRepeat::No);
        let ctrl = window.is_key_down(Key::LeftCtrl) || window.is_key_down(Key::RightCtrl);
        let enter = hit(Key::Enter) || hit(Key::NumPadEnter);
        if let Some(mut word) = self.picker {
            let press = |k| window.is_key_pressed(k, KeyRepeat::Yes) as u16;
            let step = press(Key::Right)
                + 1023 * press(Key::Left)
                + 32 * press(Key::Down)
                + 992 * press(Key::Up);
            word = (word & !1023) | (word.wrapping_add(step) & 1023);
            let delta = press(Key::RightBracket) + 7 * press(Key::LeftBracket);
            self.picker = Some((word.wrapping_add(delta << 10)) & 0x1fff);
            if hit(Key::Escape) || hit(Key::T) || hit(Key::F8) {
                self.picker = None;
            } else if enter {
                self.choose_tile(self.picker.unwrap());
            }
            return false;
        }
        if self.confirm && (hit(Key::Escape) || hit(Key::C)) {
            self.confirm = false;
            return false;
        }
        if hit(Key::Escape) || hit(Key::F8) {
            if self.map == doc.saved {
                return true;
            }
            self.confirm = true;
            return false;
        }
        if self.confirm && hit(Key::D) {
            return true;
        }
        let save_and_leave = self.confirm && enter;
        if save_and_leave || (ctrl && hit(Key::S)) {
            self.note = match doc.save(&self.map) {
                Ok(()) if save_and_leave => return true,
                Ok(()) => {
                    self.confirm = false;
                    format!("Saved {:02X}.patch", doc.id)
                }
                Err(e) => {
                    self.confirm = false;
                    eprintln!("{e}");
                    e
                }
            }
        }
        if self.confirm {
            return false;
        }
        if ctrl
            && hit(Key::Z)
            && let Some(map) = self.undo.pop()
        {
            self.redo.push(std::mem::replace(&mut self.map, map));
            self.note = "Undo".into();
        }
        if ctrl
            && hit(Key::Y)
            && let Some(map) = self.redo.pop()
        {
            self.undo.push(std::mem::replace(&mut self.map, map));
            self.note = "Redo".into();
        }
        for (key, layer) in [
            (Key::Key1, Layer::Front),
            (Key::Key2, Layer::Back),
            (Key::Key3, Layer::Both),
        ] {
            if hit(key) {
                self.layer = layer
            }
        }
        if hit(Key::T) {
            self.start = None;
            let word = self.brush.as_ref().map_or(0x0400, |b| {
                b.cells().next().unwrap().1[usize::from(self.layer == Layer::Back)]
            });
            self.picker = Some(word & 0x1fff);
            return false;
        }
        if hit(Key::G) {
            self.grid ^= true
        }
        if hit(Key::Tab) {
            self.solo ^= true
        }
        if hit(Key::Delete) {
            self.brush = Some(Brush {
                size: [1, 1],
                source: None,
                tiles: vec![Some([0, 0])],
            });
            self.note = "Eraser".into()
        }
        if hit(Key::R)
            && let Some(p) = self.cursor
        {
            self.checkpoint();
            for l in 0..2 {
                if self.layer.includes(l) {
                    let i = index(p, l);
                    self.map[i] = doc.base[i];
                }
            }
        }
        if let Some(b) = &mut self.brush {
            if hit(Key::H) {
                b.flip(true)
            }
            if hit(Key::V) {
                b.flip(false)
            }
            let step = hit(Key::RightBracket) as u16 + 7 * hit(Key::LeftBracket) as u16;
            for pair in b.tiles.iter_mut().flatten() {
                for (l, t) in pair.iter_mut().enumerate() {
                    if self.layer.includes(l) && *t != 0 {
                        *t = (*t & !0x1c00) | (t.wrapping_add(step << 10) & 0x1c00);
                        if hit(Key::P) {
                            *t ^= 0x2000
                        }
                    }
                }
            }
        }
        let scroll = window.get_scroll_wheel().map_or(0., |(_, y)| y);
        if scroll > 0. || hit(Key::Equal) {
            self.zoom_to((self.zoom + 1).min(4))
        }
        if scroll < 0. || hit(Key::Minus) {
            self.zoom_to((self.zoom - 1).max(1))
        }
        if hit(Key::Home) {
            self.zoom_to(1)
        }
        if !ctrl {
            let step = |k| window.is_key_pressed(k, KeyRepeat::Yes) as isize;
            let delta = [step(Key::D) - step(Key::A), step(Key::S) - step(Key::W)];
            if delta != [0, 0] || hit(Key::Space) {
                let mut pos = self.cursor.unwrap_or([
                    self.origin[0] + PADDED / 2 / self.zoom,
                    self.origin[1] + ROWS / 2 / self.zoom,
                ]);
                for i in 0..2 {
                    let n = [PADDED, ROWS][i];
                    pos[i] = pos[i].saturating_add_signed(delta[i]).min(n - 1);
                    self.origin[i] =
                        self.origin[i].clamp((pos[i] + 1).saturating_sub(n / self.zoom), pos[i]);
                }
                self.keyboard = Some(pos);
                if hit(Key::Space) && self.brush.is_some() {
                    self.checkpoint();
                    self.paint(pos);
                }
            }
        }
        let held = |k| window.is_key_down(k) as isize;
        if [Key::Left, Key::Right, Key::Up, Key::Down]
            .into_iter()
            .any(|k| window.is_key_down(k))
        {
            self.keyboard = None;
        }
        self.pan(
            held(Key::Right) - held(Key::Left),
            held(Key::Down) - held(Key::Up),
        );
        false
    }
    fn choose_tile(&mut self, word: u16) {
        if self.layer == Layer::Both {
            self.layer = Layer::Front
        }
        self.brush = Some(Brush {
            size: [1, 1],
            source: None,
            tiles: vec![Some([word; 2])],
        });
        self.note = format!("Tile {:03X}   Palette {}", word & 1023, word >> 10);
        self.picker = None;
    }
    fn draw(&self, p: &Picture, doc: &Document, font: &Font, buf: &mut [u32]) {
        let mut bar = Image {
            width: W,
            height: HEIGHT - H,
            pixels: vec![[16, 24, 37, 255]; W * (HEIGHT - H)],
        };
        let text = [225, 233, 251, 255];
        let bright = [92, 232, 226, 255];
        let accent = [255, 203, 102, 255];
        let dirty = self.map != doc.saved;
        let size = self.brush.as_ref().map_or([0, 0], |b| b.size);
        let mode = if self.solo && self.layer != Layer::Both {
            " solo"
        } else {
            ""
        };
        bar.write(
            font,
            10,
            7,
            &format!(
                "MAP {:02X}    {}{}    Zoom {}x    Brush {}x{}    {}",
                doc.id,
                self.layer.name(),
                mode,
                self.zoom,
                size[0],
                size[1],
                if dirty { "Unsaved" } else { "" }
            ),
            bright,
        );
        if let Some(word) = self.picker {
            bar.write(
                font,
                10,
                23,
                &format!("Tile {:03X}    Palette {}", word & 1023, word >> 10),
                accent,
            );
        } else if let Some([x, y]) = self.cursor {
            let at = index([x, y], 0);
            bar.write(
                font,
                10,
                23,
                &format!(
                    "X {x:03}   Y {y:02}     1   {:04X}     2   {:04X}",
                    self.map[at],
                    self.map[at + LAYER]
                ),
                text,
            )
        }
        let status = if self.picker.is_some() {
            "Tileset    Click to pick    Arrows and Enter select    [ ] palette    Esc back"
        } else if self.confirm {
            "Unsaved. Enter save and exit    D discard    Esc cancel"
        } else {
            &self.note
        };
        bar.write(font, 320, 8, status, accent);
        bar.write(
            font,
            320,
            24,
            "1 or 2 layer    3 both    Tab solo    G grid    Arrows pan    Wheel zoom    Home fit",
            text,
        );
        bar.write(font,10,TOP+8,
            "Right drag pick   Alt right-click toggle   Left paint   Delete erase   R restore   H V flip   [ ] palette   P priority",
            text,
        );
        bar.write(
            font,
            10,
            TOP + 26,
            "F4 world    T tileset    WASD move    Space paint    Ctrl Z undo    Ctrl Y redo    Ctrl S save patch    F8 or Esc return",
            bright,
        );
        for (i, [r, g, b, _]) in bar.pixels.into_iter().enumerate() {
            buf[if i < TOP * W { i } else { i + W * H }] = u32::from_be_bytes([0, r, g, b])
        }
        let z = self.zoom;
        let stride = 8 * z;
        let palette = p.colors.map(|c| {
            let channel = |i: u32| ((c as u32 >> i) & 31) * 255 / 31;
            channel(0) << 16 | channel(5) << 8 | channel(10)
        });
        if let Some(word) = self.picker {
            buf[TOP * W..(TOP + H) * W].fill(0x0b121d);
            let selected = (word & 1023) as usize;
            for tile in 0..1024 {
                let x = tile % 32;
                let y = tile / 32;
                let start = (TOP + y * 16) * W + (W - H) / 2 + x * 16;
                for v in 0..16 {
                    for u in 0..16 {
                        let color = p.atlas[(tile + 256) * 64 + v / 2 * 8 + u / 2] as usize;
                        let border = u == 0 || v == 0 || u == 15 || v == 15;
                        buf[start + v * W + u] = if border && tile == selected {
                            GOLD
                        } else if border && self.cursor == Some([x, y]) {
                            CYAN
                        } else if color == 0 {
                            [0x1a2636, 0x243245][(x + y) % 2]
                        } else {
                            palette[(word >> 10) as usize * 16 + color]
                        };
                    }
                }
            }
            return;
        }
        let preview = self
            .cursor
            .filter(|_| self.start.is_none() && !self.selecting)
            .zip(self.brush.as_ref());
        for gy in 0..ROWS.div_ceil(z) {
            for gx in 0..PADDED.div_ceil(z) {
                let [x, y] = [self.origin[0] + gx, self.origin[1] + gy];
                let at = index([x, y], 0);
                let mut pair = if x < PADDED && y < ROWS {
                    [self.map[at], self.map[at + LAYER]]
                } else {
                    [0, 0]
                };
                if let Some(([cx, cy], brush)) = preview
                    && let Some(sample) = brush.at([cx, cy], [x, y])
                {
                    for l in 0..2 {
                        if self.layer.includes(l) {
                            pair[l] = sample[l]
                        }
                    }
                }
                if self.solo {
                    for l in 0..2 {
                        if !self.layer.includes(l) {
                            pair[l] = 0
                        }
                    }
                }
                if pair[1] & 0x2000 > pair[0] & 0x2000 {
                    pair.swap(0, 1)
                }
                for v in 0..8 {
                    let top = gy * stride + v * z;
                    if top >= H {
                        break;
                    }
                    for u in 0..8 {
                        let left = gx * stride + u * z;
                        if left >= W {
                            break;
                        }
                        let mut rgb = palette[0];
                        for &tile in &pair {
                            let px = if tile & 0x4000 == 0 { u } else { 7 - u };
                            let py = if tile & 0x8000 == 0 { v } else { 7 - v };
                            let t = tile as usize;
                            let c = p.atlas[(256 + (t & 1023)) * 64 + py * 8 + px] as usize;
                            if c != 0 {
                                rgb = palette[(t >> 10 & 7) * 16 + c];
                                break;
                            }
                        }
                        for j in top..(top + z).min(H) {
                            let i = (j + TOP) * W + left;
                            buf[i..i + z.min(W - left)].fill(rgb);
                        }
                    }
                }
                let left = gx * stride;
                let top = TOP + gy * stride;
                let guide = x == BORDER || x == BORDER + COLUMNS;
                if self.grid || guide {
                    for j in top..(top + stride).min(TOP + H) {
                        let px = &mut buf[j * W + left];
                        *px = if guide {
                            CYAN
                        } else {
                            (*px >> 1 & 0x7f7f7f) + 0x242424
                        }
                    }
                }
                if self.grid {
                    for px in &mut buf[top * W + left..top * W + (left + stride).min(W)] {
                        *px = (*px >> 1 & 0x7f7f7f) + 0x242424
                    }
                }
            }
        }
        let mut outline = |a: Point, b: Point, color| {
            let bounds = |i: usize, n: usize| {
                let coord = |v: usize| (v.saturating_sub(self.origin[i]) * stride).min(n);
                (coord(a[i].min(b[i])), coord(a[i].max(b[i]) + 1))
            };
            let (l, r) = bounds(0, W);
            let (t, b) = bounds(1, H);
            if l == r {
                return;
            }
            for j in t..b {
                let row = &mut buf[(TOP + j) * W..][l..r];
                if j == t || j + 1 == b {
                    row.fill(color)
                } else {
                    row[0] = color;
                    row[row.len() - 1] = color
                }
            }
        };
        // Keep the source visible while choosing tiles, even between clicks.
        if let Some(a) = self.start {
            if let Some(b) = self.cursor {
                outline(a, b, GOLD)
            }
        } else if self.selecting {
            if let Some(brush) = &self.brush
                && let Some([cx, cy]) = brush.source
            {
                for ([dx, dy], _) in brush.cells() {
                    let p = [cx + dx, cy + dy];
                    outline(p, p, GOLD);
                }
            }
            if let Some(p) = self.cursor {
                outline(p, p, CYAN)
            }
        } else if let Some([x, y]) = self.cursor {
            if let Some(brush) = &self.brush
                && brush.tiles.contains(&None)
            {
                for ([dx, dy], _) in brush.cells() {
                    let p = [x + dx, y + dy];
                    outline(p, p, GOLD);
                }
            } else {
                outline(
                    [x, y],
                    [x + size[0].saturating_sub(1), y + size[1].saturating_sub(1)],
                    GOLD,
                )
            }
        }
    }

    fn run(&mut self, doc: &mut Document, p: &Picture, font: &Font) -> Result<bool> {
        let mut window = Window::new(
            &format!(
                "Shadowjog   |   Tilemap {:02X}   |   {}",
                doc.id,
                doc.path.display()
            ),
            W,
            HEIGHT,
            WindowOptions {
                resize: true,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
        window.set_target_fps(60);
        let mut buf = vec![0; W * HEIGHT];
        let mut painting = false;
        let mut picked = false;
        let mut was_right = false;
        let mut alt_press = false;
        while window.is_open() {
            self.mouse(&window);
            if window.is_key_pressed(Key::F4, KeyRepeat::No) {
                if self.map == doc.saved {
                    return Ok(true);
                }
                self.note = "Save tile changes before opening World".into();
            }
            if self.keys(&window, doc) {
                break;
            }
            self.mouse(&window);
            let left = window.get_mouse_down(MouseButton::Left);
            let right = window.get_mouse_down(MouseButton::Right);
            let alt = alt_down(&mut window);
            if !right {
                alt_press = false
            }
            self.selecting = alt || alt_press;
            picked &= left;
            if let Some(word) = self.picker {
                if left && let Some([x, y]) = self.cursor {
                    self.choose_tile((word & 0x1c00) | (x + y * 32) as u16);
                    picked = true;
                    self.mouse(&window);
                }
            } else if !self.confirm && !picked {
                if right && !was_right && alt {
                    alt_press = true;
                    if let Some(p) = self.cursor {
                        self.toggle_tile(p)
                    }
                } else if right {
                    if !alt_press && self.start.is_none() {
                        self.start = self.cursor
                    }
                } else if let Some(a) = self.start.take() {
                    if let Some(b) = self.cursor {
                        self.brush = Some(Brush::sample(&self.map, a, b));
                        self.note.clear();
                    }
                } else if left
                    && !self.selecting
                    && self.brush.is_some()
                    && let Some(p) = self.cursor
                {
                    if !painting {
                        self.checkpoint()
                    }
                    self.paint(p);
                    painting = true;
                }
            }
            was_right = right;
            painting &= left;
            self.draw(p, doc, font, &mut buf);
            window
                .update_with_buffer(&buf, W, HEIGHT)
                .map_err(|e| e.to_string())?;
        }
        Ok(false)
    }
}

impl Game<'_> {
    pub fn edit_map(&mut self) -> Result<Option<u16>> {
        self.host.pause_for_editor();
        let result = self.edit_session();
        self.host.resume_from_editor();
        match result {
            Ok(v) => Ok(v),
            Err(e) => {
                eprintln!("Editor: {e}");
                Ok(None)
            }
        }
    }
    fn edit_session(&mut self) -> Result<Option<u16>> {
        let Some(doc) = self.active_map.as_mut() else {
            return Ok(None);
        };
        let picture = self.devices.picture();
        let Some(view) = &picture.map else {
            return Ok(None);
        };
        let studio = Canvas::new(&doc.saved).run(doc, picture, self.host.font.as_ref().unwrap())?;
        if *view.cells != doc.saved[..] {
            let map = doc.saved.clone();
            let camera = view.camera;
            self.refresh_tiles(map, camera)?;
        }
        let result = if studio { studio::run(self) } else { Ok(None) };
        // The mesh overlay shows the edits when it is made anew.
        self.devices.change_map(|m| m.effect = None);
        self.load_surfaces();
        result
    }
    fn refresh_tiles(&mut self, map: Vec<u16>, camera: [i32; 2]) -> Result {
        self.install_map(&map)?;
        // Refresh the circular playfield immediately. Subsequent scroll
        // strips read the same edited cells from the game's map.
        self.at_once(|g| {
            for layer in 0..2 {
                let mut page = [0u16; 1024];
                let [left, top] = camera.map(|v| v.max(0) as usize / 8);
                for x in left + 1..(left + 33).min(COLUMNS) {
                    for y in top + 1..(top + 33).min(ROWS) {
                        page[(y % 32) * 32 + x % 32] = map[index([x + BORDER, y], layer)];
                    }
                }
                video::tiles(
                    &mut g.devices,
                    0x7000 + layer as u16 * 1024,
                    bytemuck::cast_slice(&page),
                );
            }
            g.devices.change_map(|m| m.cells = map.into());
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::levels;
    use crate::state::Field;
    use crate::state::tables::BACK;
    use std::fs;

    #[test]
    fn patterned_brush_preserves_gaps_and_selected_blanks() {
        let mut map = vec![42; 2 * LAYER];
        map[index([4, 3], 0)] = 7;
        map[index([4, 3], 1)] = 8;
        map[index([2, 4], 0)] = 0;
        map[index([2, 4], 1)] = 9;
        let mut c = Canvas::new(&map);
        c.toggle_tile([4, 3]);
        c.toggle_tile([2, 4]);
        c.toggle_tile([0, 0]);
        c.toggle_tile([0, 0]);
        assert_eq!(map, c.map);
        let b = c.brush.as_ref().unwrap();
        assert_eq!(b.source, Some([2, 3]));
        assert_eq!(b.size, [3, 2]);
        assert_eq!(b.at([10, 8], [10, 8]), None);
        assert_eq!(b.at([10, 8], [10, 9]), Some([0, 9]));
        c.paint([10, 8]);
        for l in 0..2 {
            assert_eq!(c.map[index([10, 8], l)], 42);
            assert_eq!(c.map[index([11, 9], l)], 42);
            assert_eq!(c.map[index([12, 8], l)], 7 + l as u16);
        }
        assert_eq!(c.map[index([10, 9], 0)], 0);
        assert_eq!(c.map[index([10, 9], 1)], 9);
        c.brush.as_mut().unwrap().flip(true);
        c.layer = Layer::Back;
        c.paint([PADDED - 1, ROWS - 1]);
        assert_eq!(c.map[2 * LAYER - 1], 0x4008);
        assert_eq!(c.map[LAYER - 1], 42);
        c.brush = Some(Brush::sample(&map, [2, 3], [4, 4]));
        c.toggle_tile([3, 3]);
        assert_eq!(c.brush.as_ref().unwrap().cells().count(), 5);
        assert_eq!(c.brush.as_ref().unwrap().at([2, 3], [3, 3]), None);
        c.choose_tile(123);
        c.toggle_tile([4, 3]);
        c.toggle_tile([4, 3]);
        assert!(c.brush.is_none());
    }

    #[test]
    fn rectangular_brush_and_layers() {
        let mut map = vec![0; 2 * LAYER];
        for i in 0..4 {
            let p = [i % 2, i / 2];
            map[index(p, 0)] = i as u16 + 1;
            map[index(p, 1)] = 0x2010 + i as u16;
        }
        let mut c = Canvas::new(&map);
        let mut brush = Brush::sample(&map, [1, 1], [0, 0]);
        assert_eq!(brush.size, [2, 2]);
        brush.flip(true);
        brush.flip(false);
        c.brush = Some(brush);
        c.layer = Layer::Front;
        c.paint([10, 4]);
        assert_eq!(c.map[index([10, 4], 0)], 0xc004);
        assert_eq!(c.map[index([11, 5], 0)], 0xc001);
        assert_eq!(c.map[index([11, 5], 1)], 0);
        c.layer = Layer::Both;
        c.paint([PADDED - 1, ROWS - 1]);
        assert_eq!(c.map[2 * LAYER - 1], 0xe013);
        assert_eq!(c.map[0], 1);
        c.choose_tile(0x040a);
        assert!(c.layer == Layer::Front);
        c.paint([0, 0]);
        assert_eq!(c.map[0], 0x040a);
        assert_eq!(c.map[LAYER], 0x2010);
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn editor_preview_and_live_refresh() {
        let mut game = crate::test_game(99999);
        let id = 0x21;
        let base = game
            .at_once(|g| {
                g.load_map(id)?;
                g.draw_tiles(None)?;
                for i in 1..=g.get(Field::ColorCount(0)) {
                    let index = g.get(Field::MapPalette(2 * i as u32));
                    video::colors(
                        &mut g.devices,
                        (i * 16 + 1) as u8,
                        &g.rom.at(crate::assets::Asset::MapPalettes + (index << 5))[..30],
                    );
                }
                Ok(levels::expand(id, &levels::cells(g)))
            })
            .unwrap();
        // An empty directory still gets the patch included by the build.
        let doc = Document::open(
            std::path::Path::new("target/no-local-map-patches"),
            id,
            &base,
        )
        .unwrap();
        let mut c = Canvas::new(&doc.saved);
        game.keep_map(Some(doc.saved.clone())).unwrap();
        let h = &mut game.devices;
        video::set(h, crate::devices::settings::Setting::Brightness, 15);
        for _ in 0..2 {
            h.elapse(360000);
            h.tick()
        }
        let mut buf = vec![0; W * HEIGHT];
        for z in [1, 2, 3, 4, 1] {
            c.zoom_to(z);
            c.pan(500, 500);
            c.draw(
                h.picture(),
                &doc,
                game.host.font.as_ref().unwrap(),
                &mut buf,
            );
        }
        assert!(
            buf[TOP * W..(TOP + H) * W]
                .iter()
                .any(|&v| v != 0 && v != CYAN)
        );
        let font = game.host.font.as_ref().unwrap();
        c.toggle_tile([5, 4]);
        c.toggle_tile([7, 5]);
        c.selecting = true;
        c.cursor = Some([10, 10]);
        c.draw(h.picture(), &doc, font, &mut buf);
        let edge = |x: usize, y: usize| (TOP + y * 8) * W + x * 8;
        assert_eq!(buf[edge(5, 4)], GOLD);
        assert_eq!(buf[edge(7, 5)], GOLD);
        assert_eq!(buf[edge(10, 10)], CYAN);
        c.selecting = false;
        c.draw(h.picture(), &doc, font, &mut buf);
        assert_eq!(buf[edge(10, 10)], GOLD);
        assert_eq!(buf[edge(12, 11)], GOLD);
        assert_ne!(buf[edge(11, 10)], GOLD);
        c = Canvas::new(&doc.saved);
        c.draw(h.picture(), &doc, font, &mut buf);
        if std::env::var_os("EDITOR_CAPTURE").is_some() {
            let mut data = format!("P6\n{W} {HEIGHT}\n255\n").into_bytes();
            for pixel in &buf {
                data.extend_from_slice(&pixel.to_be_bytes()[1..])
            }
            fs::create_dir_all("target/frames").unwrap();
            fs::write("target/frames/editor.ppm", data).unwrap();
        }
        c.picker = Some(0x1fff);
        c.draw(
            h.picture(),
            &doc,
            game.host.font.as_ref().unwrap(),
            &mut buf,
        );
        let at = index([BORDER + 35, 34], 1);
        c.map[at] = 0x4234;
        c.map[0] = 0x1234;
        game.refresh_tiles(c.map, [255, 249]).unwrap();
        assert_eq!(
            BACK.word(&mut game, (2 * ((COLUMNS + 35) * ROWS + 34)) as u32),
            0x4234
        );
        let h = &mut game.devices;
        for _ in 0..2 {
            h.elapse(360000);
            h.tick()
        }
        let p = h.picture();
        assert_eq!(p.map.as_ref().unwrap().cells[0], 0x1234);
        let addr = 2 * (0x7400 + 2 * 32 + 3);
        assert_eq!(p.memory[addr..addr + 2], [0x34, 0x42]);
    }
}
