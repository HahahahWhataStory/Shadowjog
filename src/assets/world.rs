//! Editable scene entrances. Only a saved .room replaces the original lists.
//! A custom entrance uses a real scene for palette, tile allocation and music.
use crate::Game;
use crate::Result;
use crate::assets::Assets;
use crate::assets::{Asset, Place};
use crate::scene::collision::{BOUNDS, BoxId, END, FIRST_ACTOR_BOX};
use crate::state::Field;
use crate::state::tables::TEXT;
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

pub const FIRST: u16 = 0x200;
pub const WALL: usize = 0;
pub const OBJECT: usize = 1;
pub const SCRIPT: usize = 2;
pub const EXIT: usize = 3;
pub const TALK: usize = 4;
pub const SIGHT: usize = 5;
pub const NAMES: [&str; 6] = [
    "Collision",
    "Objects",
    "Triggers",
    "Exits",
    "Dialogue",
    "Shot cover",
];

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Entry {
    pub bounds: [u16; 6],
    pub value: u16,
    // Objects use the high bit for a door link, otherwise a dialogue node.
    // On triggers and exits a nonzero value means fire only on entry.
    pub extra: u16,
}
impl Entry {
    pub fn door(&self) -> Option<u16> {
        (self.extra & 0x8000 != 0).then_some(self.extra & 0x7fff)
    }
    pub fn talk(&self) -> u16 {
        if self.door().is_some() { 0 } else { self.extra }
    }
    fn contains(&self, p: [u16; 3]) -> bool {
        (0..3).all(|i| (self.bounds[i]..=self.bounds[i + 3]).contains(&p[i]))
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Reply {
    pub label: String,
    pub next: u16,
    pub cost: u16,
    pub script: u16,
}
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Node {
    pub line: String,
    pub replies: [Reply; 2],
}
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Room {
    pub id: u16,
    pub base: u16,
    pub blank: bool,
    pub spawn: [u16; 4],
    pub layers: [Vec<Entry>; 6],
    pub nodes: Vec<Node>,
}

pub fn descriptor(rom: Assets, id: u16) -> Option<Place> {
    if id > 0x1f1 {
        return None;
    }
    let offset = rom.u16(Asset::Scenes + 9 * id as usize) as usize;
    (offset != 65535).then_some(Asset::SceneData + ((offset & 0x8000) << 1) + (offset & 0x7fff))
}

pub fn path(dir: &Path, id: u16) -> PathBuf {
    dir.join(format!("{id:03X}.room"))
}
pub fn read(dir: &Path, id: u16) -> Result<Option<String>> {
    match fs::read_to_string(path(dir, id)) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
fn number(s: &str) -> Result<u16> {
    s.parse().map_err(|_| format!("Invalid number {s}"))
}
fn numbers<const N: usize>(s: &str) -> Result<[u16; N]> {
    s.split_whitespace()
        .map(number)
        .collect::<Result<Vec<_>>>()?
        .try_into()
        .map_err(|_| "Wrong field count".into())
}
impl Room {
    pub fn encode(&self) -> String {
        let [x, y, z, f] = self.spawn;
        let mut out = format!(
            "ShadowjogRoom 1 {} {} {} {x} {y} {z} {f}\n",
            self.id, self.base, self.blank as u8
        );
        for (i, items) in self.layers.iter().enumerate() {
            for e in items {
                let [a, b, c, d, f, g] = e.bounds;
                writeln!(out, "{i} {a} {b} {c} {d} {f} {g} {} {}", e.value, e.extra).unwrap();
            }
        }
        for n in &self.nodes {
            writeln!(out, "Say {}", n.line).unwrap();
            for r in &n.replies {
                writeln!(out, "{} {} {}|{}", r.next, r.cost, r.script, r.label).unwrap();
            }
        }
        out
    }
    pub fn decode(s: &str, id: u16) -> Result<Self> {
        let mut lines = s.lines();
        let [key, base, blank, x, y, z, f] = numbers(
            lines
                .next()
                .and_then(|l| l.strip_prefix("ShadowjogRoom 1 "))
                .ok_or("Unknown room format")?,
        )?;
        if key != id || blank > 1 {
            return Err("Wrong room header".into());
        }
        let mut room = Self {
            id,
            base,
            blank: blank == 1,
            spawn: [x, y, z, f],
            ..Self::default()
        };
        while let Some(l) = lines.next() {
            if let Some(line) = l.strip_prefix("Say ") {
                let mut node = Node {
                    line: line.into(),
                    ..Default::default()
                };
                for r in &mut node.replies {
                    let (data, text) = lines
                        .next()
                        .and_then(|l| l.split_once('|'))
                        .ok_or("Missing reply")?;
                    let [next, cost, script] = numbers(data)?;
                    *r = Reply {
                        label: text.into(),
                        next,
                        cost,
                        script,
                    };
                }
                room.nodes.push(node);
            } else {
                let [i, a, b, c, d, f, g, value, extra] = numbers(l)?;
                room.layers
                    .get_mut(i as usize)
                    .ok_or("Unknown layer")?
                    .push(Entry {
                        bounds: [a, b, c, d, f, g],
                        value,
                        extra,
                    });
            }
        }
        Ok(room)
    }
    pub fn validate(&self, g: &Game) -> Result {
        if descriptor(g.rom, self.base).is_none()
            || self.id < FIRST && (self.base != self.id || self.blank)
            || self.id > 0x7fff
        {
            return Err("Invalid template or scene".into());
        }
        if self.spawn[3] > 7 || self.spawn[..3].iter().any(|&v| v > 1023) {
            return Err("Invalid entrance".into());
        }
        if self.layers[OBJECT].len() > 40 {
            return Err("At most 40 placed objects".into());
        }
        if self.layers[SIGHT].len() > 255 {
            return Err("At most 255 cover boxes".into());
        }
        if self.nodes.len() > 0x7fff {
            return Err("Too many dialogue nodes".into());
        }
        let destination = |id| {
            descriptor(g.rom, id).is_some()
                || ((FIRST..=0x7fff).contains(&id)
                    && (id == self.id || path(&g.patches, id).is_file()))
        };
        let node = |n: u16| n as usize <= self.nodes.len();
        let script = |n| g.argument_bytes(n) == Ok(0);
        let mut links = 0;
        for (i, list) in self.layers.iter().enumerate() {
            for e in list {
                let [a, b, c, d, f, h] = e.bounds;
                if (a > d || b > f || c > h)
                    && !(matches!(i, WALL | SIGHT)
                        && [a, b, c]
                            .into_iter()
                            .zip([d, f, h])
                            .all(|(lo, hi)| (lo as i16) <= (hi as i16)))
                {
                    return Err(format!("Reversed bounds in {}", NAMES[i]));
                }
                if i == OBJECT && (a > 2047 || b > 2047 || c > 1023) {
                    return Err("Object outside world coordinates".into());
                }
                if matches!(i, WALL | SCRIPT | EXIT) {
                    links += usize::from((d / 64 % 16).saturating_sub(a / 64 % 16) + 1)
                        * usize::from((f / 64 % 16).saturating_sub(b / 64 % 16) + 1);
                }
                match i {
                    OBJECT
                        if e.value > 0x208a
                            || e.value % 7 != 0
                            || !node(e.talk())
                            || e.door().is_some_and(|id| !destination(id)) =>
                    {
                        return Err("Check object ID, door and dialogue".into());
                    }
                    SCRIPT if !script(e.value) => {
                        return Err(format!(
                            "Missing script or arguments required {:03X}",
                            e.value
                        ));
                    }
                    EXIT if !destination(e.value) => {
                        return Err(format!("Missing exit scene {:03X}", e.value));
                    }
                    TALK if e.value == 0 || !node(e.value) => {
                        return Err("Choose an existing dialogue node".into());
                    }
                    _ => (),
                }
            }
        }
        // Reserve four links per mobile actor.
        if [WALL, SCRIPT, EXIT]
            .map(|i| self.layers[i].len())
            .iter()
            .sum::<usize>()
            > FIRST_ACTOR_BOX.0 as usize / 12
            || links > 1072 - 44 * 4
        {
            return Err("Collision grid capacity exceeded".into());
        }
        let text = |s: &str, len| s.len() <= len && s.bytes().all(|c| (32..=126).contains(&c));
        for n in &self.nodes {
            if !text(&n.line, 100) {
                return Err("Use up to 100 printable ASCII characters".into());
            }
            for r in &n.replies {
                if !node(r.next) || !text(&r.label, 20) || r.script != 0 && !script(r.script) {
                    return Err("Check reply text, link or script".into());
                }
            }
        }
        Ok(())
    }
    pub fn save(&self, g: &Game, disk: &mut Option<String>) -> Result {
        self.validate(g)?;
        if read(&g.patches, self.id)? != *disk {
            return Err("Room changed on disk. Reopen before editing.".into());
        }
        let file = path(&g.patches, self.id);
        let tmp = file.with_extension(format!("room.{}.tmp", std::process::id()));
        let data = self.encode();
        fs::create_dir_all(&g.patches)
            .and_then(|_| fs::write(&tmp, &data))
            .and_then(|_| fs::rename(tmp, file))
            .map_err(|e| e.to_string())?;
        *disk = Some(data);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum Action {
    Door(u16),
    Talk(u16),
}

#[derive(Default)]
pub struct Runtime {
    pub room: Option<Room>,
    pub actions: Vec<(u32, u16, Action)>,
    inside: Vec<(usize, usize)>,
}

impl Game<'_> {
    pub fn enter_world(&mut self, id: u16) -> Result<u16> {
        self.world = Runtime::default();
        if self.levels.is_none() && id < FIRST {
            return Ok(id);
        }
        let Some(text) = read(&self.patches, id)? else {
            if id >= FIRST {
                return Err(format!("Missing custom scene {id:03X}"));
            }
            return Ok(id);
        };
        let parsed = Room::decode(&text, id).and_then(|r| {
            r.validate(self)?;
            Ok(r)
        });
        let room = match parsed {
            Ok(r) => r,
            Err(e) if id < FIRST => {
                eprintln!("Ignoring scene {id:03X}: {e}");
                return Ok(id);
            }
            Err(e) => return Err(e),
        };
        let base = room.base;
        // Newly drawn exits must be entered on foot. A return door can
        // overlap the spawn point without immediately bouncing the player back.
        let [x, y, z, _] = room.spawn;
        for (i, e) in room.layers[EXIT].iter().enumerate() {
            if e.extra != 0 && e.contains([x, y, z]) {
                self.world.inside.push((EXIT, i));
            }
        }
        self.world.room = Some(room);
        Ok(base)
    }
    pub fn world_boxes(&mut self) -> Result {
        let Some(room) = &self.world.room else {
            return Ok(());
        };
        let entries: Vec<_> = [WALL, SCRIPT, EXIT]
            .into_iter()
            .flat_map(|i| {
                room.layers[i]
                    .iter()
                    .map(move |e| (e.bounds, if i == WALL { 0 } else { END }))
            })
            .collect();
        self.at_once(|g| {
            g.set(Field::NextLink(0), 0);
            for p in (0..512).step_by(2) {
                g.set(Field::SceneryCell(p), END);
            }
            let mut b = BoxId(0);
            for (bounds, owner) in entries {
                for (axis, v) in BOUNDS.into_iter().zip(bounds) {
                    b.set(g, axis, v);
                }
                b.set_owner(g, owner);
                g.link_box(b);
                b = b.next();
            }
            let links = g.get(Field::NextLink(0));
            g.set(Field::SceneryEnd(0), b.0);
            g.set(Field::SceneryLinks(0), links);
            Ok(())
        })
    }

    pub fn world_triggers(&mut self, pos: [u16; 3]) -> Result<bool> {
        let room = self.world.room.as_ref().unwrap();
        let mut actions = vec![];
        let mut now = vec![];
        for layer in [SCRIPT, TALK, EXIT] {
            for (i, e) in room.layers[layer].iter().enumerate() {
                if e.contains(pos) {
                    now.push((layer, i));
                    if (layer == SCRIPT && e.extra == 0) || !self.world.inside.contains(&(layer, i))
                    {
                        actions.push((layer, e.value));
                    }
                }
            }
        }
        self.world.inside = now;
        for (layer, id) in actions {
            match layer {
                EXIT => {
                    self.load_scene(id)?;
                    return Ok(true);
                }
                TALK => self.world_dialogue(id)?,
                _ => {
                    self.spawn_script(id, None)?;
                }
            }
        }
        self.drawing_time(660)?;
        Ok(false)
    }

    pub fn world_dialogue(&mut self, index: u16) -> Result {
        self.with_menu_input(|g| g.dialogue_nodes(index))
    }
    fn dialogue_nodes(&mut self, mut index: u16) -> Result {
        self.hide_cursor()?;
        self.close_messages()?;
        let win = self.window(2, 14, 28, 12)?;
        while index > 0 {
            let node = self.world.room.as_ref().unwrap().nodes[index as usize - 1].clone();
            self.mark(&format!("Dialogue {index}"));
            self.clear_window(win)?;
            let mut row = 0;
            let mut line = String::new();
            let mut width = 0;
            for word in node.line.split_whitespace() {
                let size = word.bytes().map(|b| self.letter_width(b)).sum::<u16>();
                if width + size > 190 && !line.is_empty() {
                    self.dialogue_line(win, row, &line)?;
                    row += 1;
                    line.clear();
                    width = 0;
                }
                for b in word.bytes() {
                    let w = self.letter_width(b);
                    if width + w > 190 {
                        self.dialogue_line(win, row, &line)?;
                        row += 1;
                        line.clear();
                        width = 0;
                    }
                    line.push(b as char);
                    width += w;
                }
                width += self.letter_width(32);
                line.push(' ');
            }
            self.dialogue_line(win, row, line.trim_end())?;
            let replies: Vec<_> = node
                .replies
                .iter()
                .filter(|r| !r.label.is_empty())
                .collect();
            if replies.is_empty() {
                self.dismiss()?;
                break;
            }
            for (i, r) in replies.iter().enumerate() {
                let mut label = r.label.clone();
                if r.cost != 0 {
                    write!(label, " ({}Y)", r.cost).unwrap();
                }
                self.dialogue_line(win, 6 + i as u16, &format!("  {label}"))?;
            }
            let mut choice = 0;
            index = 0;
            loop {
                self.position(win, 0, 6 + choice);
                self.label(0x70b4)?;
                let edge = loop {
                    let e = self.next_input()?;
                    if e != 0 {
                        break e;
                    }
                };
                if edge & 0x2000 != 0 {
                    break;
                }
                if edge & 0xc00 != 0 && replies.len() == 2 {
                    self.position(win, 0, 6 + choice);
                    self.label(0x70bd)?;
                    choice ^= 1;
                } else if edge & 0xd0c0 != 0 {
                    let reply = replies[choice as usize];
                    if !self.take_nuyen(reply.cost) {
                        self.dialogue_line(win, 9, "Not enough nuyen")?;
                        continue;
                    }
                    if reply.script != 0 {
                        self.spawn_script(reply.script, None)?;
                    }
                    index = reply.next;
                    break;
                }
            }
        }
        self.close_window(win)?;
        self.controller_edges()
    }
    fn dialogue_line(&mut self, win: u16, row: u16, text: &str) -> Result {
        self.position(win, 0, row);
        for (i, b) in text.bytes().chain([0]).enumerate() {
            TEXT.set(self, i as u32, b);
        }
        self.print()
    }
}
