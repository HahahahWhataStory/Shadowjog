//! What uses a script: objects, scenes, conversations and spells.
use super::rom::*;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) const SCENES: u32 = 0x1dd;
const OBJECTS: u32 = 1191;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Use {
    Object,
    Trigger,
    Spell,
    Conversation,
    Spawn,
}
pub(super) struct Object {
    pub name: String,
    pub script: usize,
    pub state: u32,
    pub kind: u32,
}
pub(super) struct Reply {
    pub tag: u32,
    pub learns: Vec<u32>,
    pub script: Option<usize>,
    pub said: u32,
}
/// Names by number, each with a note if it leaves some of the text out.
pub(super) type Names = BTreeMap<i64, (String, String)>;
#[derive(Default)]
pub(super) struct Catalogue {
    pub texts: Names,
    pub keywords: Names,
    pub kinds: Names,
    pub conversations: Names,
}

pub(super) struct World<'a> {
    pub rom: Rom<'a>,
    /// Who starts each script: the kind, its number and a name.
    pub origin: Vec<Vec<(Use, u32, String)>>,
    pub kind_names: BTreeMap<i64, String>,
    pub objects: BTreeMap<u32, Object>,
    /// Objects in the order the scenes name them.
    pub placed: Vec<u32>,
    pub scenes_of: HashMap<u32, Vec<u32>>,
    pub scenes: HashSet<u32>,
    pub roster: Vec<(u32, String)>,
    pub replies: BTreeMap<u32, Vec<Reply>>,
    // Filled in by `names`.
    pub names: Vec<String>,
    pub folders: Vec<&'static str>,
    pub called: Vec<Vec<usize>>,
    pub users: BTreeMap<u32, Vec<usize>>,
    pub speaker: BTreeMap<u32, String>,
    /// The kinds of the parameters of each script.
    pub kinds: Vec<Vec<Option<&'static str>>>,
    pub catalogue: Catalogue,
    pub speech: HashMap<u32, String>,
    pub scene_names: BTreeMap<i64, String>,
}

impl<'a> World<'a> {
    pub fn new(rom: Rom<'a>) -> Self {
        let mut roster: Vec<(u32, String)> = vec![];
        for i in 0..13 {
            let object = rom.word(0x809683 + 2 * i);
            roster.push((object, rom.text(rom.word(0x809705 + 2 * i))))
        }
        let mut world = Self {
            rom,
            origin: vec![vec![]; COUNT],
            kind_names: (1..0x113)
                .map(|t| (t, rom.type_name(t)))
                .filter(|(_, name)| !name.is_empty())
                .collect(),
            objects: BTreeMap::new(),
            placed: vec![],
            scenes_of: HashMap::new(),
            scenes: HashSet::new(),
            roster,
            replies: BTreeMap::new(),
            names: vec![String::new(); COUNT],
            folders: vec![""; COUNT],
            called: vec![vec![]; COUNT],
            users: BTreeMap::new(),
            speaker: BTreeMap::new(),
            kinds: (0..COUNT).map(|i| vec![None; rom.arguments(i)]).collect(),
            catalogue: Catalogue::default(),
            speech: HashMap::new(),
            scene_names: BTreeMap::new(),
        };
        for n in 0..OBJECTS {
            let (o, p) = (7 * n, 0x8db031 + 7 * n);
            let kind = rom.word(p + 3);
            let member = world.roster.iter().find(|(id, _)| *id == o);
            let mut name = member.map(|(_, name)| name.clone()).unwrap_or_default();
            if name.is_empty() {
                name = rom.type_name(kind.into())
            }
            if name.is_empty() {
                name = "Object".into()
            }
            let object = Object {
                name,
                script: rom.word(p + 5) as usize,
                state: rom.word(p + 1),
                kind,
            };
            world.objects.insert(o, object);
        }
        for scene in 0..SCENES {
            world.scene(scene)
        }
        for used in [true, false] {
            for (o, object) in &world.objects {
                if object.script < COUNT && world.scenes_of.contains_key(o) == used {
                    world.origin[object.script].push((Use::Object, *o, object.name.clone()))
                }
            }
        }
        for spell in 0..6 {
            let at = 2 * (spell + 6);
            let name = rom.text(rom.word(0x80e786 + at));
            let name = name.split(" lv").next().unwrap();
            let name = name.split(" (").next().unwrap();
            for (table, who) in [
                (0x80e7ce, "cast by a party member"),
                (0x80e7da, "chosen by Jake"),
                (0x80e7e6, "cast by Jake"),
            ] {
                let s = rom.word(table + at) as usize;
                if s < COUNT {
                    world.origin[s].push((Use::Spell, spell, format!("{name}, {who}")))
                }
            }
        }
        for c in 0..0x8b {
            world.conversation(c)
        }
        world
    }
    /// Objects, then boxes that redraw the picture, script triggers and exits.
    fn scene(&mut self, scene: u32) {
        let rom = self.rom;
        let a = rom.word(0x8d92af + 9 * scene);
        let mut p = ((0x99 + (a >> 15)) << 16 | a | 0x8000) + 4;
        let list = |p: u32, size: u32, at: u32| -> Vec<u32> {
            (0..rom.byte(p))
                .map(|i| rom.word(p + 1 + size * i + at))
                .collect()
        };
        let things = list(p, 6, 4);
        p += 1 + 6 * rom.byte(p);
        p += 1 + 12 * rom.byte(p);
        let scripts = list(p, 14, 12);
        p += 1 + 14 * rom.byte(p);
        let exits = list(p, 14, 12);
        // Unused table entries do not parse as a layout.
        if things.iter().any(|o| o % 7 != 0 || *o >= 7 * OBJECTS)
            || scripts.iter().any(|x| *x as usize >= COUNT)
            || exits.iter().any(|x| *x >= 0x200)
        {
            return;
        }
        self.scenes.insert(scene);
        for o in things {
            let scenes = self.scenes_of.entry(o).or_default();
            if scenes.is_empty() {
                self.placed.push(o)
            }
            if !scenes.contains(&scene) {
                scenes.push(scene)
            }
        }
        for x in scripts {
            self.origin[x as usize].push((Use::Trigger, scene, hex(scene.into())))
        }
    }
    fn conversation(&mut self, c: u32) {
        let rom = self.rom;
        let at = 0x8d0000 | rom.word(0x80947a + 2 * c);
        let mut p = at + 4;
        while rom.byte(p) != 0xf8 && p < at + 4000 {
            let (tag, n, flags) = (rom.byte(p), rom.byte(p + 1), rom.byte(p + 2));
            if n < 4 {
                break;
            }
            let data = p + 3 + (flags & 15);
            let script = (flags & 128 != 0).then(|| rom.word(data) as usize);
            if let Some(s) = script.filter(|s| *s < COUNT) {
                let topic = match tag {
                    0xff => "the greeting".into(),
                    0xfe => "ordinary talk".into(),
                    0xfd => "an unknown keyword".into(),
                    _ => format!("\"{}\"", rom.keyword(tag)),
                };
                self.origin[s].push((Use::Conversation, c, topic))
            }
            let reply = Reply {
                tag,
                learns: (0..flags & 15).map(|i| rom.byte(p + 3 + i)).collect(),
                script,
                said: rom.word(data + if script.is_some() { 2 } else { 0 }),
            };
            self.replies.entry(c).or_default().push(reply);
            p += 1 + n
        }
    }
    pub fn object_name(&self, o: i64) -> String {
        match u32::try_from(o).ok().and_then(|o| self.objects.get(&o)) {
            Some(object) => format!("OBJ.{}_{o:03X}", title(&object.name)),
            None => hex(o),
        }
    }
}
