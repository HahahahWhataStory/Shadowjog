//! Paused world editor. A separate painter reconstructs the tile sheets and
//! scenery of other maps, leaving the live game and its script tasks alone.
use super::*;
use crate::assets::Asset;
use crate::assets::levels;
use crate::assets::meshes;
use crate::assets::world::*;
use crate::devices::Devices;
use crate::devices::picture::TileSources;
use crate::host::Host;
use crate::scene::collision::{BOUNDS, BoxId};
use crate::scripts::effects::Art;
use crate::state::{Field, Ref};
use std::{cell::RefCell, collections::BTreeMap, fs, rc::Rc};

struct Scene {
    room: Room,
    saved: Option<String>,
    tiles: Document,
    mesh: meshes::Document,
    /// Its entries, as edited here.
    meshes: Vec<Entry>,
    graphics: meshes::Graphics,
    picture: Picture,
    pixels: Vec<u32>,
}
impl Scene {
    fn open(game: &Game, id: u16) -> Result<Self> {
        let disk = read(&game.patches, id)?;
        let room = disk.as_ref().map(|s| Room::decode(s, id)).transpose()?;

        let base = room.as_ref().map_or(id, |r| r.base);
        let desc = descriptor(game.rom, base).ok_or("Unknown entrance")?;
        let map = game.rom.at(desc)[0] as u16;
        let bytes = game.rom.0;
        let devices = Devices::new(std::sync::Arc::clone(bytes), None);
        let mut g = Game::new(bytes, devices, Host::new(true, true, usize::MAX)?);
        let mut original = Room {
            id,
            base,
            ..Default::default()
        };
        let (mut boxes, mut boxless) = (vec![], vec![]);
        let mut graphics = meshes::Graphics {
            sources: vec![TileSources::EMPTY; 1024],
            ..Default::default()
        };
        g.at_once(|g| {
            g.load_map(map)?;
            g.draw_tiles(Some(&mut graphics.sources))?;
            boxless = g.boxless_shapes(&mut graphics)?;
            boxes = g.map_boxes()?;
            let bg = g.get(Field::Backdrop(0));
            video::colors(&mut g.devices, 0, &bg.to_le_bytes());
            for i in 1..=g.get(Field::ColorCount(0)) {
                let index = g.get(Field::MapPalette(2 * i as u32));
                video::colors(
                    &mut g.devices,
                    (i * 16 + 1) as u8,
                    &g.rom.at(Asset::MapPalettes + (index << 5))[..30],
                );
            }
            if room.is_none() {
                let record = Asset::Scenes + 9 * base as usize;
                let [x, y, z] = [3, 5, 7].map(|i| g.rom.u16(record + i));
                original.spawn = [x, y, z, g.rom.at(record + 2)[0] as u16];
                let mut p = desc + 5;
                for _ in 0..g.rom.at(desc + 4)[0] {
                    let [a, b, value] = [0, 2, 4].map(|i| g.rom.u16(p + i));
                    p += 6;
                    let (x, y, z) = (a & 2047, b & 2047, a >> 11 | b >> 11 << 5);
                    original.layers[OBJECT].push(Entry {
                        bounds: [x, y, z, x, y, z],
                        value,
                        extra: 0,
                    });
                }
                g.set_place(Ref::SceneBoxes, p);
                g.build_boxes()?;
                let mut b = BoxId(0);
                while b.0 < g.get(Field::SceneryEnd(0)) {
                    if b.owner(g) == 0 {
                        original.layers[WALL].push(Entry {
                            bounds: BOUNDS.map(|axis| b.get(g, axis)),
                            ..Default::default()
                        });
                    }
                    b = b.next();
                }
                p += 1 + 12 * g.rom.at(p)[0] as usize;
                for layer in [SCRIPT, EXIT] {
                    let count = g.rom.at(p)[0];
                    p += 1;
                    for _ in 0..count {
                        original.layers[layer].push(Entry {
                            bounds: std::array::from_fn(|i| g.rom.u16(p + 2 * i)),
                            value: g.rom.u16(p + 12),
                            extra: 0,
                        });
                        p += 14;
                    }
                }
                // Marks precede the line-of-sight boxes.
                p += 1 + 6 * g.rom.at(p)[0] as usize;
                let count = g.rom.at(p)[0];
                p += 1;
                for _ in 0..count {
                    original.layers[SIGHT].push(Entry {
                        bounds: std::array::from_fn(|i| g.rom.u16(p + 2 * i)),
                        ..Default::default()
                    });
                    p += 12;
                }
            }
            graphics.flat.extend(g.ground_graphics()?);
            Ok(())
        })?;
        let room = room.unwrap_or(original);
        let tiles = Self::tiles(game, &room, map)?;
        if room.blank {
            boxes.clear();
            boxless.clear()
        }
        let mut mesh = meshes::Document::open(
            &game.patches,
            tiles.id,
            meshes::derive(boxes, boxless.clone()),
        )?;
        if mesh.derived && !room.blank {
            mesh.saved = meshes::complete(mesh.saved, &boxless, &tiles.saved, &graphics)
        }
        video::set(
            &mut g.devices,
            crate::devices::settings::Setting::Brightness,
            15,
        );
        for _ in 0..2 {
            g.devices.elapse(360000);
            g.devices.tick();
        }
        let mut scene = Self {
            room,
            saved: disk,
            tiles,
            meshes: mesh.saved.clone(),
            mesh,
            graphics,
            picture: g.devices.picture().clone(),
            pixels: vec![],
        };
        scene.redraw(game);
        Ok(scene)
    }
    fn tiles(g: &Game, room: &Room, map: u16) -> Result<Document> {
        let base = if room.blank {
            vec![0; 2 * LAYER]
        } else {
            let path = g
                .levels
                .as_ref()
                .ok_or("No levels directory")?
                .join(format!("{map:02X}.map"));
            levels::decode(&fs::read_to_string(path).map_err(|e| e.to_string())?)?
        };
        Document::open(
            &g.patches,
            if room.id >= FIRST { room.id } else { map },
            &base,
        )
    }
    fn redraw(&mut self, g: &Game) {
        let mut pixels = vec![0; W * HEIGHT];
        Canvas::new(&self.tiles.saved).draw(
            &self.picture,
            &self.tiles,
            g.host.font.as_ref().unwrap(),
            &mut pixels,
        );
        self.pixels = pixels[TOP * W..(TOP + H) * W].to_vec();
    }
}

/// The meshes of a scene for the shader of a mod.
pub(crate) fn packed_meshes(g: &Game, id: u16) -> Result<Vec<u32>> {
    let s = Scene::open(g, id)?;
    let baked = meshes::bake(&s.tiles.saved, &s.graphics, &s.meshes);
    Ok(meshes::pack(&baked, &s.meshes))
}
/// The meshes of a scene as an effect for the picture of its map.
pub(crate) fn mesh_overlay(g: &Game, id: u16) -> Result<Art> {
    let s = Scene::open(g, id)?;
    let baked = meshes::bake(&s.tiles.saved, &s.graphics, &s.meshes);
    Ok(Art {
        name: "meshes".into(),
        source: include_str!("../render/meshes.wgsl").into(),
        size: (meshes::WIDTH as u32, meshes::HEIGHT as u32),
        rgba: meshes::paint(&baked),
        meshes: false,
    })
}

fn catalog(g: &Game) -> Vec<(u16, Vec<u16>)> {
    let mut maps = BTreeMap::<u16, Vec<u16>>::new();
    for scene in 0..=0x1f1 {
        if let Some(p) = descriptor(g.rom, scene) {
            maps.entry(g.rom.at(p)[0] as u16).or_default().push(scene);
        }
    }
    if let Ok(files) = fs::read_dir(&g.patches) {
        for f in files.flatten() {
            if let Some(s) = f.file_name().to_str().and_then(|n| n.strip_suffix(".room"))
                && let Ok(id) = u16::from_str_radix(s, 16)
                && (FIRST..=0x7fff).contains(&id)
            {
                maps.insert(id, vec![id]);
            }
        }
    }
    maps.into_iter().collect()
}

// The padded map origin is nine tiles to the left of the playfield.
fn screen(x: u16, y: u16, z: u16) -> [i32; 2] {
    let (a, b) = (x as i16 as i32, y as i16 as i32);
    [
        384 + 8 * BORDER as i32 + b - a,
        768 - (a + b) / 2 - z as i32,
    ]
}
fn ground([x, y]: [i32; 2], z: u16) -> [u16; 2] {
    let d = x - 384 - 8 * BORDER as i32;
    let a = 768 - y - z as i32 - d.div_euclid(2);
    [a, a + d].map(|v| v.clamp(0, 1023) as u16)
}
const WIDTH: usize = W + 260;
const HIGH: usize = 648;
const Y: i32 = 60;
const INK: u32 = 0xe6edf8;
const DIM: u32 = 0x9caec6;
const PANEL: u32 = 0x18263b;
/// Meshes belong to the map and have a file of their own. All other layers are
/// those of the room.
const MESH: usize = NAMES.len();
const TABS: usize = MESH + 1;
const TAB: usize = 129;
const COLORS: [u32; TABS] = [
    0xff736b, 0x55ddd8, 0xfac25b, 0x91ed81, 0xd398ff, 0x68a3ff, 0xf2f2f2,
];
const PAGE: usize = 20;
type XY = [i32; 2];

struct Surface<'a> {
    font: &'a Font,
    buf: Vec<u32>,
}
impl Surface<'_> {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        for row in self.buf.chunks_exact_mut(WIDTH).skip(y).take(h) {
            row[x..(x + w).min(WIDTH)].fill(c);
        }
    }
    fn text(&mut self, x: usize, y: usize, s: &str, c: u32) {
        let mut img = Image {
            width: WIDTH - x,
            height: 8,
            pixels: vec![[0; 4]; (WIDTH - x) * 8],
        };
        let [_, r, g, b] = c.to_be_bytes();
        img.write(self.font, 0, 0, s, [r, g, b, 255]);
        for (i, p) in img.pixels.iter().enumerate() {
            if p[3] != 0 {
                self.buf[(y + i / img.width) * WIDTH + x + i % img.width] = c;
            }
        }
    }
    fn line(&mut self, [x, y]: XY, [a, b]: XY, c: u32) {
        if [x, y, a, b].iter().any(|v| v.abs() > 4096) {
            return;
        }
        let steps = (x - a).abs().max((y - b).abs()).max(1);
        for i in 0..=steps {
            let u = x + (a - x) * i / steps;
            let v = y + (b - y) * i / steps;
            if (0..W as i32).contains(&u) && (0..H as i32).contains(&v) {
                self.buf[(v + Y) as usize * WIDTH + u as usize] = c;
            }
        }
    }
    fn pin(&mut self, [x, y]: XY, c: u32, r: i32) {
        self.line([x - r, y], [x + r, y], c);
        self.line([x, y - r], [x, y + r], c);
        if (5..W as i32 - 5).contains(&x) && (5..H as i32 - 5).contains(&y) {
            self.rect(x as usize - 2, (y + Y) as usize - 2, 5, 5, c);
        }
    }
    fn area(&mut self, e: &Entry, c: u32, selected: bool) {
        let [x, y, z, a, b, h] = e.bounds;
        let points = [[x, y], [a, y], [a, b], [x, b]];
        for i in 0..4 {
            let [u, v] = points[i];
            let [l, t] = points[(i + 1) % 4];
            self.line(screen(u, v, z), screen(l, t, z), c);
            if selected {
                self.line(screen(u, v, h), screen(l, t, h), c);
                self.line(screen(u, v, z), screen(u, v, h), c);
            }
        }
        self.pin(center(e), c, if selected { 9 } else { 4 });
    }
}
fn center(e: &Entry) -> XY {
    let [x, y, z, a, b, _] = e.bounds.map(|v| v as i16);
    screen(x.midpoint(a) as u16, y.midpoint(b) as u16, z as u16)
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Map,
    Browse,
    Link,
    Graph,
}
struct Typing(Rc<RefCell<String>>);
impl minifb::InputCallback for Typing {
    fn add_char(&mut self, c: u32) {
        if (32..=126).contains(&c) {
            self.0.borrow_mut().push(c as u8 as char);
        }
    }
}
struct Picker {
    options: Vec<(String, String)>,
    query: String,
    row: usize,
}
impl Picker {
    fn matches(&self) -> Vec<&(String, String)> {
        let term = self.query.to_ascii_lowercase();
        self.options
            .iter()
            .filter(|(id, name)| {
                name.to_ascii_lowercase().contains(&term) || id.to_ascii_lowercase().contains(&term)
            })
            .collect()
    }
}
/// The map with its meshes over it, for the entries it was made from.
struct Overlay {
    entries: Vec<Entry>,
    baked: Vec<meshes::Pixel>,
    pixels: Vec<u32>,
    missing: usize,
}
struct Studio {
    overlay: Option<Overlay>,
    plain: bool,
    picker: Option<Picker>,
    scene: Scene,
    clean: Option<Room>,
    history: Vec<(Room, Vec<Entry>)>,
    maps: Vec<(u16, Vec<u16>)>,
    thumbs: BTreeMap<u16, Vec<u32>>,
    names: BTreeMap<u16, String>,
    page: Page,
    browser: usize,
    layer: usize,
    index: usize,
    node: usize,
    field: usize,
    drag: Option<(XY, bool)>,
    input: Option<String>,
    note: String,
    solo: bool,
}
impl Studio {
    fn new(g: &Game, scene: Scene) -> Self {
        let maps = catalog(g);
        let browser = maps
            .iter()
            .position(|(id, _)| *id == scene.tiles.id)
            .unwrap_or(0)
            / PAGE;
        let names = g
            .api("api/objects.lua", "OBJ")
            .into_iter()
            .map(|(s, n)| (n, s))
            .collect();
        Self {
            overlay: None,
            plain: false,
            picker: None,
            clean: Some(scene.room.clone()),
            scene,
            history: vec![],
            maps,
            thumbs: BTreeMap::new(),
            names,
            page: Page::Map,
            browser,
            layer: WALL,
            index: 0,
            node: 0,
            field: 0,
            drag: None,
            input: None,
            note: String::new(),
            solo: false,
        }
    }
    fn dirty(&self) -> bool {
        self.clean.as_ref() != Some(&self.scene.room) || self.scene.meshes != self.scene.mesh.saved
    }
    fn list(&self) -> &Vec<Entry> {
        if self.layer == MESH {
            &self.scene.meshes
        } else {
            &self.scene.room.layers[self.layer]
        }
    }
    fn list_mut(&mut self) -> &mut Vec<Entry> {
        if self.layer == MESH {
            &mut self.scene.meshes
        } else {
            &mut self.scene.room.layers[self.layer]
        }
    }
    fn name(&self) -> &'static str {
        NAMES.get(self.layer).copied().unwrap_or("Meshes")
    }
    /// Height at which the pointer draws. New meshes stand on the main floor.
    fn level(&self) -> u16 {
        Some(&self.scene.meshes)
            .filter(|_| self.layer == MESH)
            .and_then(|l| l.iter().find(|e| e.value == meshes::FLOOR))
            .map_or(self.scene.room.spawn[2], |e| e.bounds[5])
    }
    fn refresh_overlay(&mut self) {
        let s = &self.scene;
        if self.overlay.as_ref().is_some_and(|o| o.entries == s.meshes) {
            return;
        }
        let baked = meshes::bake(&s.tiles.saved, &s.graphics, &s.meshes);
        let blend = |(&under, over): (&u32, &[u8])| {
            let [_, r, g, b] = under.to_be_bytes();
            let a = over[3] as u32;
            let mix = |u: u8, o: u8| ((u as u32 * (255 - a) + o as u32 * a) / 255) as u8;
            u32::from_be_bytes([0, mix(r, over[0]), mix(g, over[1]), mix(b, over[2])])
        };
        self.overlay = Some(Overlay {
            entries: s.meshes.clone(),
            pixels: s
                .pixels
                .iter()
                .zip(meshes::paint(&baked).chunks_exact(4))
                .map(blend)
                .collect(),
            missing: baked
                .iter()
                .filter(|p| p.face == meshes::Face::Unknown)
                .count(),
            baked,
        });
    }
    /// The entry whose mesh is at a point of the map's picture.
    fn mesh_at(&self, [x, y]: XY) -> Option<usize> {
        let p = &self.overlay.as_ref()?.baked[y as usize * W + x as usize];
        (!matches!(p.face, meshes::Face::Empty | meshes::Face::Unknown)).then_some(p.entry)
    }
    fn checkpoint(&mut self) {
        if self.history.len() == 64 {
            self.history.remove(0);
        }
        let s = &self.scene;
        self.history.push((s.room.clone(), s.meshes.clone()));
    }
    fn open(&mut self, g: &Game, id: u16) -> Result {
        if self.dirty() {
            return Err("Save first or use Ctrl R to revert".into());
        }
        let scene = Scene::open(g, id)?;
        self.clean = Some(scene.room.clone());
        self.scene = scene;
        self.overlay = None;
        self.history.clear();
        self.index = 0;
        self.node = 0;
        self.field = 0;
        self.page = Page::Map;
        self.browser = self
            .maps
            .iter()
            .position(|(n, _)| *n == self.scene.tiles.id)
            .unwrap_or(0)
            / PAGE;
        Ok(())
    }
    fn create(&mut self, g: &Game, blank: bool) -> Result {
        if self.dirty() {
            return Err("Save or revert the room first".into());
        }
        let id = (FIRST..=0x7fff)
            .find(|&n| {
                !path(&g.patches, n).exists() && !g.patches.join(format!("{n:02X}.patch")).exists()
            })
            .ok_or("No free map ID")?;
        let mut room = self.scene.room.clone();
        room.id = id;
        room.blank = blank || room.blank;
        if blank {
            room.layers = Default::default();
            room.nodes.clear();
            room.spawn = [428, 428, 64, 0];
        }
        let map = g.rom.at(descriptor(g.rom, room.base).unwrap())[0] as u16;
        let mut tiles = Scene::tiles(g, &room, map)?;
        if !blank {
            tiles.saved.clone_from(&self.scene.tiles.saved);
        }
        let entries = if blank {
            meshes::derive(vec![], vec![])
        } else {
            self.scene.meshes.clone()
        };
        self.scene.mesh = meshes::Document::open(&g.patches, id, entries)?;
        self.scene.meshes.clone_from(&self.scene.mesh.saved);
        self.overlay = None;
        self.scene.tiles = tiles;
        self.scene.room = room;
        self.clean = None;
        self.scene.saved = None;
        self.scene.redraw(g);
        self.history.clear();
        self.index = 0;
        self.node = 0;
        self.field = 0;
        self.note = format!("New map {id:03X}. Ctrl S to create, then T to paint.");
        Ok(())
    }
    fn save(&mut self, g: &Game) -> Result {
        let s = &mut self.scene;
        let new = self.clean.is_none();
        // A clone does not have the boxes of its original to go back to.
        if new || s.meshes != s.mesh.saved {
            s.mesh.save(&s.meshes)?;
            self.note = format!("Saved {:02X}.mesh.", s.mesh.id);
            if self.clean.as_ref() == Some(&s.room) {
                return Ok(());
            }
        }
        s.room.validate(g)?;
        if self.clean.is_none() && s.tiles.saved != s.tiles.base {
            s.tiles.save(&s.tiles.saved.clone())?;
        }
        s.room.save(g, &mut s.saved)?;
        self.clean = Some(s.room.clone());
        self.maps = catalog(g);
        self.note = format!("Saved {:03X}.room. F5 to enter.", s.room.id);
        Ok(())
    }
    fn entry(&self) -> Option<&Entry> {
        self.list().get(self.index)
    }
    fn pick(&mut self, g: &Game, entrances: Option<&[u16]>) -> Result {
        let field = self
            .fields()
            .get(self.field)
            .ok_or("Select an ID or dialogue link")?
            .0;
        let mut choices = vec![];
        match field {
            "Kind" => choices.extend(
                meshes::KINDS
                    .iter()
                    .enumerate()
                    .map(|(i, name)| (i.to_string(), (*name).into())),
            ),
            "Object ID" => choices.extend(
                self.names
                    .iter()
                    .map(|(id, name)| (format!("{id:04X}"), name.clone())),
            ),
            "Scene ID" | "Door ID" => {
                if field == "Door ID" && entrances.is_none() {
                    choices.push(("-".into(), "No door override".into()));
                }
                let names: BTreeMap<_, _> = g
                    .api("api/scenes.lua", "SCENE")
                    .into_iter()
                    .map(|(n, id)| (id, n))
                    .collect();
                for (map, entries) in &self.maps {
                    for &id in entries {
                        if entrances.is_none_or(|ids| ids.contains(&id)) {
                            let name = names.get(&id).map_or("Custom entrance", String::as_str);
                            choices.push((format!("{id:03X}"), format!("Map {map:02X}    {name}")));
                        }
                    }
                }
            }
            "Script ID" | "Run script" => {
                let mut scripts = BTreeMap::new();
                if let Some(lua) = &g.scripts {
                    scripts.extend(lua.names());
                }
                if field == "Run script" {
                    choices.push(("0".into(), "No script".into()));
                }
                for id in (0..crate::scripts::lua::ORIGINAL_SCRIPTS).chain(
                    scripts
                        .keys()
                        .copied()
                        .filter(|&id| id >= crate::scripts::lua::ORIGINAL_SCRIPTS),
                ) {
                    if g.argument_bytes(id) == Ok(0) && (id != 0 || field != "Run script") {
                        choices.push((
                            format!("{id:03X}"),
                            scripts.get(&id).copied().unwrap_or("Bytecode").into(),
                        ));
                    }
                }
            }
            "Talk node" | "Node" | "Next node" => {
                if field != "Node" {
                    choices.push(("0".into(), "None".into()));
                }
                choices.extend(
                    self.scene
                        .room
                        .nodes
                        .iter()
                        .enumerate()
                        .map(|(i, n)| ((i + 1).to_string(), n.line.clone())),
                );
            }
            _ => return Err("Select an ID, script or node field to use the picker".into()),
        }
        self.picker = Some(Picker {
            options: choices,
            query: String::new(),
            row: 0,
        });
        Ok(())
    }
    fn fields(&self) -> Vec<(&'static str, String)> {
        let room = &self.scene.room;
        if self.page == Page::Graph {
            let Some(n) = room.nodes.get(self.node) else {
                return vec![];
            };
            let mut list = vec![("Line", n.line.clone())];
            for (i, r) in n.replies.iter().enumerate() {
                list.extend([
                    (if i == 0 { "Reply A" } else { "Reply B" }, r.label.clone()),
                    ("Next node", r.next.to_string()),
                    ("Nuyen cost", r.cost.to_string()),
                    ("Run script", format!("{:X}", r.script)),
                ]);
            }
            return list;
        }
        let mut list = vec![];
        if let Some(e) = self.entry() {
            if self.layer == MESH {
                list.push(("Kind", e.value.to_string()));
                list.push(("All art", e.extra.to_string()));
            } else if !matches!(self.layer, WALL | SIGHT) {
                list.push((
                    ["", "Object ID", "Script ID", "Scene ID", "Node"][self.layer],
                    if self.layer == TALK {
                        e.value.to_string()
                    } else {
                        format!("{:X}", e.value)
                    },
                ));
                if self.layer == OBJECT {
                    list.push(("Talk node", e.talk().to_string()));
                    list.push((
                        "Door ID",
                        e.door().map_or("-".into(), |id| format!("{id:03X}")),
                    ));
                }
                if self.layer == SCRIPT {
                    list.push(("Entry only", e.extra.to_string()));
                }
            }
            for (i, &label) in ["X", "Y", "Z", "Max X", "Max Y", "Max Z"]
                .iter()
                .enumerate()
            {
                if self.layer == MESH {
                    list.push((label, (e.bounds[i] as i16).to_string()));
                } else if self.layer != OBJECT || i < 3 {
                    list.push((label, e.bounds[i].to_string()));
                }
            }
        }
        for (i, name) in ["Start X", "Start Y", "Start Z", "Facing"]
            .into_iter()
            .enumerate()
        {
            list.push((name, room.spawn[i].to_string()));
        }
        list
    }
    fn commit(&mut self, s: &str) -> Result {
        let fields = self.fields();
        let name = fields.get(self.field).ok_or("Select a field")?.0;
        let hex = matches!(
            name,
            "Door ID" | "Object ID" | "Script ID" | "Scene ID" | "Run script"
        );
        let text = matches!(name, "Line" | "Reply A" | "Reply B");
        let value = if name == "Door ID" && (s.trim().is_empty() || s == "-") {
            u16::MAX
        } else if text {
            0
        } else if self.layer == MESH && self.page == Page::Map && s.trim().starts_with('-') {
            // Meshes may go on beyond the original's map.
            s.trim().parse::<i16>().map_err(|_| "Invalid number")? as u16
        } else {
            u16::from_str_radix(s.trim(), if hex { 16 } else { 10 })
                .map_err(|_| "Invalid number")?
        };
        let fault = match name {
            "Kind" => value as usize >= meshes::KINDS.len(),
            "All art" => value > 1,
            _ => false,
        };
        if fault {
            return Err("Kind is 0 box, 1 floor, 2 card or 3 rail. All art is 0 or 1.".into());
        }
        self.checkpoint();
        let (index, field) = (self.index, self.field);
        let room = &mut self.scene.room;
        if self.page == Page::Graph {
            let n = &mut room.nodes[self.node];
            if self.field == 0 {
                n.line = s.into();
            } else {
                let r = &mut n.replies[(self.field - 1) / 4];
                match name {
                    "Next node" => r.next = value,
                    "Run script" => r.script = value,
                    "Nuyen cost" => r.cost = value,
                    _ => r.label = s.into(),
                }
            }
        } else if self.field >= fields.len() - 4 {
            room.spawn[self.field + 4 - fields.len()] = value;
        } else {
            let layer = self.layer;
            let e = &mut self.list_mut()[index];
            match name {
                "Door ID" if value == u16::MAX => e.extra = 0,
                "Door ID" if value <= 0x7fff => e.extra = value | 0x8000,
                "Door ID" => return Err("Invalid door destination".into()),
                "Talk node" if value > 0x7fff => return Err("Invalid dialogue node".into()),
                "Talk node" | "Entry only" | "All art" => e.extra = value,
                "Kind" | "Object ID" | "Script ID" | "Scene ID" | "Node" => e.value = value,
                _ => {
                    let i = field + 4 + if layer == OBJECT { 3 } else { 6 } - fields.len();
                    e.bounds[i] = value;
                    if layer == OBJECT {
                        e.bounds[i + 3] = value;
                    }
                }
            }
        }
        Ok(())
    }
    fn place(&mut self, start: XY, end: XY, moving: bool) {
        let mut e = self.entry().cloned().unwrap_or_default();
        let z = if moving { e.bounds[2] } else { self.level() };
        let [x, y] = ground(start, z);
        let [a, b] = ground(end, z);
        self.checkpoint();
        let (layer, index, id) = (self.layer, self.index, self.scene.room.id);
        let list = self.list_mut();
        if moving && index < list.len() {
            let [cx, cy] = ground(center(&e), z);
            for (i, d) in [a as i32 - cx as i32, b as i32 - cy as i32]
                .into_iter()
                .enumerate()
            {
                for k in [i, i + 3] {
                    e.bounds[k] = if layer == MESH {
                        (e.bounds[k] as i16 as i32 + d).clamp(-512, 1535) as u16
                    } else {
                        (e.bounds[k] as i32 + d).clamp(0, 1023) as u16
                    };
                }
            }
            list[index] = e;
        } else {
            if list.is_empty() {
                e.value = match layer {
                    OBJECT => 0,
                    SCRIPT => 0,
                    EXIT => id,
                    TALK => 1,
                    _ => 0,
                };
                e.extra = u16::from(matches!(layer, SCRIPT | EXIT));
            }
            if layer == MESH {
                (e.value, e.extra) = (meshes::BOX, 0);
            }
            let h = z.saturating_add(if matches!(layer, WALL | SIGHT | MESH) {
                48
            } else {
                12
            });
            e.bounds = if layer == OBJECT {
                [a, b, z, a, b, z]
            } else {
                [x.min(a), y.min(b), z, x.max(a), y.max(b), h]
            };
            let last = list.len();
            list.push(e);
            self.index = last;
        }
        self.field = 0;
    }
}
impl Studio {
    fn draw(&mut self, g: &Game, s: &mut Surface, mouse: Option<XY>) {
        if self.layer == MESH {
            self.refresh_overlay()
        }
        s.buf.fill(0x0b1321);
        s.rect(0, 0, WIDTH, 29, PANEL);
        let room = &self.scene.room;
        s.text(
            14,
            10,
            &format!(
                "WORLD    Map {:02X}    Entrance {:03X}    {}",
                self.scene.tiles.id,
                room.id,
                if self.dirty() { "Unsaved" } else { "" }
            ),
            CYAN,
        );
        if let Some(picker) = &self.picker {
            let list = picker.matches();
            s.text(24,44,&format!("Search    {}_      {} matches     Up / Down    Page Up / Down    Enter select    Esc cancel",picker.query,list.len()),CYAN);
            for (i, (value, label)) in list.iter().skip(picker.row / 22 * 22).take(22).enumerate() {
                let y = 68 + 25 * i;
                s.rect(
                    16,
                    y,
                    WIDTH - 32,
                    23,
                    if picker.row % 22 == i {
                        0x34506b
                    } else {
                        PANEL
                    },
                );
                s.text(32, y + 7, value, GOLD);
                s.text(122, y + 7, label, INK);
            }
            return;
        }
        s.text(344,10,"B   Browse maps      N   New blank      C   Clone      T   Tiles      G   Dialogue      Ctrl S   Save      F5   Play      Esc   Back",INK);
        if matches!(self.page, Page::Browse | Page::Link) {
            let label = if self.page == Page::Link {
                "Choose exit destination"
            } else {
                "Open a map"
            };
            s.text(14,40,&format!("{label}    Page {} / {}      Left and Right change page     Click a map for its first entrance     Esc returns",self.browser+1,self.maps.len().div_ceil(PAGE)),GOLD);
            for (i, (id, entries)) in self
                .maps
                .iter()
                .skip(self.browser * PAGE)
                .take(PAGE)
                .enumerate()
            {
                let x = 6 + i % 5 * 233;
                let y = 60 + i / 5 * 140;
                let pix = self.thumbs.entry(*id).or_insert_with(|| {
                    let Ok(scene) = Scene::open(g, entries[0]) else {
                        return vec![];
                    };
                    (0..116)
                        .flat_map(|j| (0..220).map(move |k| (j * H / 116) * W + k * W / 220))
                        .map(|k| scene.pixels[k])
                        .collect()
                });
                s.rect(
                    x,
                    y,
                    224,
                    136,
                    if self.scene.tiles.id == *id {
                        0x275557
                    } else {
                        PANEL
                    },
                );
                for (j, row) in pix.chunks_exact(220).enumerate() {
                    let at = (y + j + 2) * WIDTH + x + 2;
                    s.buf[at..at + 220].copy_from_slice(row);
                }
                s.text(
                    x + 6,
                    y + 122,
                    &format!(
                        "Map {id:02X}    Scene {:03X}    ({} entries)",
                        entries[0],
                        entries.len()
                    ),
                    INK,
                );
            }
            s.text(14, 629, &self.note, GOLD);
            return;
        }
        let graph = self.page == Page::Graph;
        if graph {
            s.text(14,41,"DIALOGUE    N   Add node      Left / Right   Select node      Left click follow    Right click link    Delete remove      G   Map",CYAN);
            if let Some(n) = room.nodes.get(self.node) {
                s.rect(84, 101, 744, 110, PANEL);
                s.text(
                    105,
                    119,
                    &format!("Node {} of {}", self.node + 1, room.nodes.len()),
                    CYAN,
                );
                for (i, chunk) in n.line.as_bytes().chunks(70).enumerate() {
                    s.text(105, 150 + 17 * i, &String::from_utf8_lossy(chunk), INK);
                }
                for (i, r) in n.replies.iter().enumerate() {
                    let x = 50 + i * 432;
                    let c = [GOLD, CYAN][i];
                    s.line([456, 151], [x as i32 + 190, 220], c);
                    s.rect(x, 280, 380, 95, PANEL);
                    s.text(x + 14, 296, &format!("{}   {}", ["A", "B"][i], r.label), c);
                    s.text(
                        x + 14,
                        323,
                        &format!("Cost {}Y    Script {:03X}", r.cost, r.script),
                        DIM,
                    );
                    s.text(x + 14, 349, &format!("Next   {}", r.next), INK);
                    s.line([x as i32 + 190, 315], [x as i32 + 190, 360], c);
                    s.rect(x, 420, 380, 88, PANEL);
                    let dest = room.nodes.get(r.next.wrapping_sub(1) as usize);
                    let msg = if r.label.is_empty() {
                        "Unused reply"
                    } else if r.next == 0 {
                        "End conversation"
                    } else {
                        dest.map_or("Missing node", |n| n.line.as_str())
                    };
                    for (j, chunk) in msg.as_bytes().chunks(38).take(3).enumerate() {
                        s.text(x + 14, 436 + 17 * j, &String::from_utf8_lossy(chunk), INK);
                    }
                }
            } else {
                s.text(200, 280, "Press N to add the first dialogue node.", CYAN);
            }
            s.text(14,588,"Next node 0 ends. A nonzero cost requires payment. Script 0 has no effect. Blank replies are hidden.",DIM);
        } else {
            for i in 0..TABS {
                s.rect(
                    8 + i * TAB,
                    33,
                    TAB - 4,
                    23,
                    if self.layer == i { 0x304660 } else { PANEL },
                );
                s.text(
                    14 + i * TAB,
                    40,
                    &match NAMES.get(i) {
                        Some(name) => format!("{}  {name}  ({})", i + 1, room.layers[i].len()),
                        None => format!("{}  Meshes  ({})", i + 1, self.scene.meshes.len()),
                    },
                    COLORS[i],
                );
            }
            s.text(W + 12, 485, "Tab   Solo layer", DIM);
            let map = match &self.overlay {
                Some(o) if self.layer == MESH && !self.plain => &o.pixels,
                _ => &self.scene.pixels,
            };
            for (j, row) in map.chunks_exact(W).enumerate() {
                let at = (j + Y as usize) * WIDTH;
                s.buf[at..at + W].copy_from_slice(row);
            }
            for (i, list) in room.layers.iter().enumerate() {
                if self.layer == MESH || self.solo && self.layer != i {
                    continue;
                }
                for e in list {
                    s.area(e, COLORS[i], false);
                }
            }
            if let Some(e) = self.entry() {
                s.area(e, 0xffffff, true);
            }
            let [x, y, z, _] = room.spawn;
            s.pin(screen(x, y, z), GOLD, 12);
            if let Some(p) = mouse {
                let z = self.level();
                let [a, b] = ground(p, z);
                s.text(W + 14, 516, &format!("Pointer    {a}    {b}    {z}"), CYAN);
                if let Some((start, moving)) = self.drag {
                    if moving || self.layer == OBJECT {
                        s.pin(p, 0xffffff, 11);
                    } else {
                        let [x, y] = ground(start, z);
                        s.area(
                            &Entry {
                                bounds: [x, y, z, a, b, z],
                                ..Default::default()
                            },
                            0xffffff,
                            true,
                        );
                    }
                }
            }
            s.text(14,584,"Left click   Select nearest       Left drag   Move       Right drag   Add / copy       Shift click   Place entrance       Delete   Remove",INK);
            s.text(14,603,"Left / Right   Cycle selection      Page Up / Down   Change entrance      L   Link exit or door      Ctrl Z   Undo      Ctrl R   Revert",DIM);
        }
        s.rect(W, 30, 260, 470, PANEL);
        let title = if graph {
            "Conversation".into()
        } else {
            format!(
                "{}    {} / {}",
                self.name(),
                self.entry().map_or(0, |_| self.index + 1),
                self.list().len()
            )
        };
        s.text(W + 12, 44, &title, CYAN);
        if !graph
            && self.layer == OBJECT
            && let Some(e) = self.entry()
        {
            s.text(
                W + 12,
                63,
                self.names
                    .get(&e.value)
                    .map_or("Unknown object", String::as_str),
                GOLD,
            );
        }
        if !graph && self.layer == MESH {
            let kind = self
                .entry()
                .and_then(|e| meshes::KINDS.get(e.value as usize));
            s.text(W + 12, 63, kind.unwrap_or(&""), GOLD);
            let missing = self.overlay.as_ref().map_or(0, |o| o.missing);
            let from = if self.scene.mesh.derived {
                "Derived from the original"
            } else {
                "From the mesh file"
            };
            s.text(W + 12, 535, from, DIM);
            s.text(
                W + 12,
                552,
                &format!("Pixels without a mesh   {missing}"),
                DIM,
            );
            s.text(W + 12, 569, "M   Show or hide overlay", DIM);
        }
        for (i, (label, value)) in self.fields().into_iter().enumerate() {
            let y = 84 + i * 27;
            s.rect(
                W + 8,
                y,
                244,
                24,
                if self.field == i { 0x34506b } else { 0x101c2b },
            );
            s.text(W + 16, y + 8, label, INK);
            let clipped: String = value.chars().take(16).collect();
            s.text(
                W + 122,
                y + 8,
                &clipped,
                if self.field == i { GOLD } else { CYAN },
            );
        }
        s.text(W + 12, 407, "P    Find ID or dialogue node", CYAN);
        s.text(W + 12, 425, "Up / Down    Select property", INK);
        s.text(W + 12, 444, "Enter   Replace   Shift Enter   Edit", INK);
        s.text(W + 12, 463, "IDs hex    Coordinates decimal", DIM);
        if let Some(input) = &self.input {
            s.rect(0, 615, WIDTH, 33, 0x263e58);
            s.text(
                14,
                627,
                &format!("Edit   {input}_      Enter accept   Esc cancel"),
                GOLD,
            );
        } else {
            s.text(14, 627, &self.note, GOLD);
        }
    }

    fn update(
        &mut self,
        g: &Game,
        w: &Window,
        typed: String,
        click: bool,
        right: bool,
        pos: Option<XY>,
    ) -> Result<Option<u16>> {
        let hit = |k| w.is_key_pressed(k, KeyRepeat::No);
        let enter = hit(Key::Enter) || hit(Key::NumPadEnter);
        let ctrl = w.is_key_down(Key::LeftCtrl) || w.is_key_down(Key::RightCtrl);
        let mouse = pos.filter(|&[x, y]| (0..W as i32).contains(&x) && (0..H as i32).contains(&y));
        if let Some(picker) = &mut self.picker {
            if hit(Key::Escape) {
                self.picker = None;
                return Ok(None);
            }
            if w.is_key_pressed(Key::Backspace, KeyRepeat::Yes) {
                picker.query.pop();
                picker.row = 0;
            }
            if !typed.is_empty() {
                picker
                    .query
                    .extend(typed.chars().take(50 - picker.query.len()));
                picker.row = 0;
            }
            let last = picker.matches().len().saturating_sub(1);
            if w.is_key_pressed(Key::Down, KeyRepeat::Yes) {
                picker.row = (picker.row + 1).min(last);
            }
            if w.is_key_pressed(Key::Up, KeyRepeat::Yes) {
                picker.row = picker.row.saturating_sub(1);
            }
            if hit(Key::PageDown) {
                picker.row = (picker.row + 22).min(last);
            }
            if hit(Key::PageUp) {
                picker.row = picker.row.saturating_sub(22);
            }
            let choose = if click
                && let Some([_, y]) = pos
                && (8..558).contains(&y)
            {
                picker.row = picker.row / 22 * 22 + ((y - 8) / 25) as usize;
                true
            } else {
                enter
            };
            if choose && let Some((value, _)) = picker.matches().get(picker.row) {
                let value = value.clone();
                self.picker = None;
                self.commit(&value)?;
                self.note.clear();
            }
            return Ok(None);
        }
        if let Some(input) = &mut self.input {
            if hit(Key::Escape) {
                self.input = None;
                return Ok(None);
            }
            if w.is_key_pressed(Key::Backspace, KeyRepeat::Yes) {
                input.pop();
            }
            input.extend(typed.chars().take(100 - input.len()));
            if enter {
                let value = input.clone();
                self.input = None;
                self.commit(&value)?;
                self.note.clear();
            }
            return Ok(None);
        }
        if hit(Key::Escape) {
            if self.page != Page::Map {
                self.page = Page::Map;
                self.field = 0;
                self.note.clear();
            } else if self.dirty() {
                self.note =
                    "Unsaved. Ctrl S save, Ctrl R revert or Shift Esc discard and leave.".into();
                if w.is_key_down(Key::LeftShift) || w.is_key_down(Key::RightShift) {
                    return Ok(Some(u16::MAX));
                }
            } else {
                return Ok(Some(u16::MAX));
            }
            return Ok(None);
        }
        let cycle = |i: usize, n: usize| {
            if n == 0 {
                0
            } else if hit(Key::Left) || hit(Key::PageUp) {
                (i + n - 1) % n
            } else {
                (i + 1) % n
            }
        };
        if matches!(self.page, Page::Browse | Page::Link) {
            if hit(Key::Left) || hit(Key::Right) || hit(Key::PageUp) || hit(Key::PageDown) {
                self.browser = cycle(self.browser, self.maps.len().div_ceil(PAGE));
            }
            if click
                && let Some([x, y]) = pos
                && (0..560).contains(&y)
                && x < 1165
            {
                let i = self.browser * PAGE + (y / 140 * 5 + x / 233) as usize;
                if let Some((_, entries)) = self.maps.get(i) {
                    let id = entries[0];
                    if self.page == Page::Link {
                        let ids = entries.clone();
                        self.page = Page::Map;
                        self.field = if self.layer == OBJECT { 2 } else { 0 };
                        if ids.len() > 1 {
                            self.pick(g, Some(&ids))?;
                        } else {
                            self.commit(&format!("{id:X}"))?;
                        }
                    } else {
                        self.open(g, id)?;
                    }
                }
            }
            return Ok(None);
        }
        if ctrl && hit(Key::S) {
            self.save(g)?;
            return Ok(None);
        }
        if ctrl && (hit(Key::Z) || hit(Key::R)) {
            if hit(Key::R) {
                self.scene.room = self.clean.clone().ok_or("Shift Esc discards a new room")?;
                self.scene.meshes.clone_from(&self.scene.mesh.saved);
                self.history.clear();
            } else if let Some((room, meshes)) = self.history.pop() {
                self.scene.room = room;
                self.scene.meshes = meshes;
            }
            self.index = self.index.min(self.list().len().saturating_sub(1));
            self.node = self.node.min(self.scene.room.nodes.len().saturating_sub(1));
            self.field = 0;
            self.note.clear();
            return Ok(None);
        }
        if hit(Key::F5) {
            if self.dirty() {
                return Err("Save the room before playing".into());
            }
            if self.scene.saved.is_some() {
                self.scene.room.validate(g)?;
            }
            return Ok(Some(self.scene.room.id));
        }
        if hit(Key::G) {
            self.page = if self.page == Page::Map {
                Page::Graph
            } else {
                Page::Map
            };
            self.field = 0;
            self.drag = None;
        }
        let fields = self.fields();
        if !fields.is_empty() {
            if hit(Key::Down) {
                self.field = (self.field + 1) % fields.len();
            }
            if hit(Key::Up) {
                self.field = (self.field + fields.len() - 1) % fields.len();
            }
            if click
                && let Some([x, y]) = pos
                && x >= W as i32
                && y >= 24
                && ((y - 24) / 27) < fields.len() as i32
            {
                self.field = ((y - 24) / 27) as usize;
            }
            if hit(Key::P) {
                self.pick(g, None)?;
                return Ok(None);
            }
            if enter && self.field < fields.len() {
                self.input = Some(
                    if w.is_key_down(Key::LeftShift) || w.is_key_down(Key::RightShift) {
                        fields[self.field].1.clone()
                    } else {
                        String::new()
                    },
                );
                return Ok(None);
            }
        }
        if self.page == Page::Graph {
            if hit(Key::Delete) && !self.scene.room.nodes.is_empty() {
                let removed = self.node as u16 + 1;
                let room = &self.scene.room;
                if room.layers[OBJECT].iter().any(|e| e.extra == removed)
                    || room.layers[TALK].iter().any(|e| e.value == removed)
                    || room
                        .nodes
                        .iter()
                        .enumerate()
                        .any(|(i, n)| i != self.node && n.replies.iter().any(|r| r.next == removed))
                {
                    return Err("Unlink this node before deleting it".into());
                }
                self.checkpoint();
                let room = &mut self.scene.room;
                room.nodes.remove(self.node);
                let adjust = |id: &mut u16| {
                    if *id > removed {
                        *id -= 1;
                    }
                };
                for e in &mut room.layers[OBJECT] {
                    if e.door().is_none() {
                        adjust(&mut e.extra);
                    }
                }
                for e in &mut room.layers[TALK] {
                    adjust(&mut e.value);
                }
                for n in &mut room.nodes {
                    for r in &mut n.replies {
                        adjust(&mut r.next);
                    }
                }
                self.node = self.node.saturating_sub(1);
                self.field = 0;
            } else if hit(Key::N) {
                self.checkpoint();
                self.node = self.scene.room.nodes.len();
                self.scene.room.nodes.push(Node::default());
                self.field = 0;
            } else if hit(Key::Left) || hit(Key::Right) {
                self.node = cycle(self.node, self.scene.room.nodes.len());
                self.field = 0;
            } else if (click || right)
                && let Some([x, y]) = mouse
                && (220..448).contains(&y)
                && let Some(n) = self.scene.room.nodes.get(self.node)
            {
                let reply = usize::from(x > 456);
                let next = n.replies[reply].next;
                if right {
                    self.field = 2 + reply * 4;
                    self.pick(g, None)?;
                    return Ok(None);
                }
                if next > 0 && next as usize <= self.scene.room.nodes.len() {
                    self.node = next as usize - 1;
                    self.field = 0;
                }
            }
            return Ok(None);
        }
        if hit(Key::B) {
            if self.dirty() {
                return Err("Save or revert before browsing".into());
            }
            self.page = Page::Browse;
            self.drag = None;
            return Ok(None);
        }
        if hit(Key::L) && matches!(self.layer, EXIT | OBJECT) && self.entry().is_some() {
            self.page = Page::Link;
            self.drag = None;
            return Ok(None);
        }
        if hit(Key::N) || hit(Key::C) {
            self.create(g, hit(Key::N))?;
            return Ok(None);
        }
        if hit(Key::T) {
            if self.clean.is_none() {
                return Err("Save the new map first".into());
            }
            let s = &mut self.scene;
            Canvas::new(&s.tiles.saved).run(
                &mut s.tiles,
                &s.picture,
                g.host.font.as_ref().unwrap(),
            )?;
            self.thumbs.remove(&s.tiles.id);
            s.redraw(g);
            self.overlay = None;
            self.note = "Tile editor closed. F5 reloads saved changes in play.".into();
        }
        if (hit(Key::PageUp) || hit(Key::PageDown))
            && let Some((_, ids)) = self
                .maps
                .iter()
                .find(|(key, _)| *key == self.scene.tiles.id)
        {
            let i = ids
                .iter()
                .position(|&id| id == self.scene.room.id)
                .unwrap_or(0);
            self.open(g, ids[cycle(i, ids.len())])?;
        }
        if hit(Key::Tab) {
            self.solo = !self.solo;
        }
        if hit(Key::M) && self.layer == MESH {
            self.plain = !self.plain;
        }
        for (i, k) in [
            Key::Key1,
            Key::Key2,
            Key::Key3,
            Key::Key4,
            Key::Key5,
            Key::Key6,
            Key::Key7,
        ]
        .into_iter()
        .enumerate()
        {
            if hit(k)
                || click
                    && pos.is_some_and(|[x, y]| {
                        (-27..-4).contains(&y)
                            && (0..TAB as i32 - 4).contains(&(x - 8 - (TAB * i) as i32))
                    })
            {
                self.layer = i;
                self.index = 0;
                self.field = 0;
                self.drag = None;
                self.note.clear();
            }
        }
        if hit(Key::Left) || hit(Key::Right) {
            self.index = cycle(self.index, self.list().len());
            self.field = 0;
        }
        if hit(Key::Delete) && self.entry().is_some() {
            self.checkpoint();
            let index = self.index;
            self.list_mut().remove(index);
            self.index = self.index.saturating_sub(1);
            self.field = 0;
        }
        if let Some(point) = mouse {
            if click && (w.is_key_down(Key::LeftShift) || w.is_key_down(Key::RightShift)) {
                self.checkpoint();
                let spawn = &mut self.scene.room.spawn;
                [spawn[0], spawn[1]] = ground(point, spawn[2]);
            } else if click {
                let nearest = || {
                    let distance = |e: &Entry| {
                        let [x, y] = center(e);
                        (x - point[0]).abs() + (y - point[1]).abs()
                    };
                    (0..self.list().len()).min_by_key(|&i| distance(&self.list()[i]))
                };
                let shown = (self.layer == MESH).then(|| self.mesh_at(point)).flatten();
                if let Some(i) = shown.or_else(nearest) {
                    self.index = i;
                    self.field = 0;
                    self.drag = Some((point, true));
                }
            } else if right {
                self.drag = Some((point, false));
            }
        }
        if !w.get_mouse_down(MouseButton::Left)
            && !w.get_mouse_down(MouseButton::Right)
            && let Some((start, moving)) = self.drag.take()
            && let Some(end) = mouse
            && (!moving || start != end)
        {
            self.place(start, end, moving);
        }
        Ok(None)
    }
}

pub(crate) fn run(g: &mut Game) -> Result<Option<u16>> {
    let (id, can_play) =
        g.at_once(|g| Ok((g.get(Field::Scene(0)), g.get(Field::PartyLast(0)) < 0x8000)))?;
    let mut studio = Studio::new(g, Scene::open(g, id)?);
    let mut w = Window::new(
        "Shadowjog   |   World editor",
        WIDTH,
        HIGH,
        WindowOptions {
            resize: true,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    w.set_target_fps(30);
    let typed = Rc::new(RefCell::new(String::new()));
    w.set_input_callback(Box::new(Typing(typed.clone())));
    let mut surface = Surface {
        font: g.host.font.as_ref().unwrap(),
        buf: vec![0; WIDTH * HIGH],
    };
    let mut held = [false; 2];
    while w.is_open() {
        let (width, height) = w.get_size();
        let pos = w.get_unscaled_mouse_pos(MouseMode::Discard).map(|(x, y)| {
            [
                (x as usize * WIDTH / width.max(1)) as i32,
                (y as usize * HIGH / height.max(1)) as i32 - Y,
            ]
        });
        let down = [MouseButton::Left, MouseButton::Right].map(|b| w.get_mouse_down(b));
        match studio.update(
            g,
            &w,
            typed.take(),
            down[0] && !held[0],
            down[1] && !held[1],
            pos,
        ) {
            Ok(Some(id)) if !can_play && id != u16::MAX => {
                studio.note = "Wait for a playable character before entering a scene.".into()
            }
            Ok(Some(id)) => return Ok((id != u16::MAX).then_some(id)),
            Err(e) => studio.note = e,
            _ => (),
        }
        held = down;
        studio.draw(g, &mut surface, pos);
        w.update_with_buffer(&surface.buf, WIDTH, HIGH)
            .map_err(|e| e.to_string())?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MESH_CAPTURE=001,002 stores the editor's picture of these scenes.
    #[test]
    #[ignore = "needs ROM assets"]
    fn meshes_cover_the_morgue_street() {
        let mut game = crate::test_game(99999);
        game.levels = Some("assets/levels".into());
        let mut studio = Studio::new(&game, Scene::open(&game, 1).unwrap());
        studio.layer = MESH;
        let mut surface = Surface {
            font: game.host.font.as_ref().unwrap(),
            buf: vec![0; WIDTH * HIGH],
        };
        studio.draw(&game, &mut surface, None);
        let o = studio.overlay.as_ref().unwrap();
        assert!(!studio.scene.mesh.derived);
        assert_eq!(o.missing, 0);
        // Points on the morgue, the shop opposite, the fountain and the road.
        for (at, face) in [
            ([648, 300, 100], meshes::Face::Right),
            ([500, 622, 150], meshes::Face::Left),
            ([444, 388, 100], meshes::Face::Card),
            ([560, 560, 64], meshes::Face::Top),
            // The top of the sidewalk around the square, and both of its kerbs.
            ([370, 285, 69], meshes::Face::Top),
            ([356, 400, 66], meshes::Face::Right),
            ([450, 268, 66], meshes::Face::Left),
        ] {
            let [x, y] = screen(at[0], at[1], at[2]);
            assert_eq!(o.baked[y as usize * W + x as usize].face, face, "{at:?}");
        }
        // The corridor to it has no file. Its walls come from the original.
        let hall = Scene::open(&game, 0x1f).unwrap();
        assert!(hall.mesh.derived);
        let baked = meshes::bake(&hall.tiles.saved, &hall.graphics, &hall.meshes);
        let count = |face| baked.iter().filter(|p| p.face == face).count();
        assert!(count(meshes::Face::Left) > 10_000);
        assert!(count(meshes::Face::Unknown) < 100);
        for id in std::env::var("MESH_CAPTURE")
            .iter()
            .flat_map(|v| v.split(','))
        {
            let id = u16::from_str_radix(id, 16).unwrap();
            studio.scene = Scene::open(&game, id).unwrap();
            studio.overlay = None;
            studio.draw(&game, &mut surface, None);
            let mut data = format!("P6\n{WIDTH} {HIGH}\n255\n").into_bytes();
            for p in &surface.buf {
                data.extend_from_slice(&p.to_be_bytes()[1..])
            }
            fs::create_dir_all("target/frames").unwrap();
            fs::write(format!("target/frames/mesh-{id:03X}.ppm"), data).unwrap();
        }
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn meshes_cover_all_maps() {
        // Games cannot move between threads, so each makes its own.
        const THREADS: usize = 4;
        let check = |shard: usize| {
            let mut game = crate::test_game(99999);
            game.levels = Some("assets/levels".into());
            let maps = catalog(&game).into_iter().enumerate();
            let mut count = 0;
            for (_, (map, ids)) in maps.filter(|(i, _)| i % THREADS == shard) {
                let s = Scene::open(&game, ids[0]).unwrap();
                // The morgue and ship have saved meshes. The other
                // flights come from the scenery, including mirrored ones.
                let pairs = match map {
                    0x09 | 0x44 | 0x47 | 0x6f | 0x70 | 0x7d | 0xa2 => 1,
                    0x26 => 2,
                    0x43 => 3,
                    _ => 0,
                };
                let rails = s.meshes.iter().filter(|e| e.value == meshes::RAIL).count();
                assert!(rails >= pairs * 2, "map {map:02X}: {rails} rails");
                assert!(s.meshes.len() <= meshes::MOST, "map {map:02X}");
                let baked = meshes::bake(&s.tiles.saved, &s.graphics, &s.meshes);
                if map == 0x64 {
                    let count = |kind| {
                        baked
                            .iter()
                            .filter(|p| s.meshes[p.entry].value == kind)
                            .count()
                    };
                    // The wire covers only part of the 128 x 48 partition, and
                    // the balustrade adds to it.
                    assert!((3000..4600).contains(&count(meshes::FENCE)));
                    assert!((700..1000).contains(&count(meshes::BENCH)));
                    assert!((450..600).contains(&count(meshes::PLANT)));
                }
                // Streets have raised sidewalks, in saved meshes too.
                if matches!(map, 0x08..=0x0a | 0x1a | 0x1c..=0x1e | 0x21..=0x24 | 0x27 | 0x5d) {
                    let kerbs = baked
                        .iter()
                        .filter(|p| s.meshes[p.entry].value == meshes::KERB);
                    assert!(kerbs.count() > 15_000, "map {map:02X}");
                }
                let open = baked.iter().filter(|p| p.face == meshes::Face::Unknown);
                let open = open.count();
                assert!(open < 100, "map {map:02X} has {open} pixels without a mesh");
                count += 1
            }
            count
        };
        let count: usize = std::thread::scope(|s| {
            let all: Vec<_> = (0..THREADS).map(|i| s.spawn(move || check(i))).collect();
            all.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert!(count >= 165, "{count} maps");
    }
}
