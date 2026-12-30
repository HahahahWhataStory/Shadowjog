//! The Lua files.
use super::{
    expr::*,
    names,
    rom::*,
    script::*,
    shape::{self, declare, first_sets, mentions},
    world::*,
};
use std::collections::{BTreeMap, HashSet};

fn strength(op: &str) -> u32 {
    match op {
        "or" => 1,
        "and" => 2,
        "|" => 4,
        "~" => 5,
        "&" => 6,
        "<<" | ">>" => 7,
        "+" | "-" => 9,
        "*" => 10,
        _ => 3,
    }
}
/// For what needs no brackets anywhere, and for what has a sign in front.
const ATOM: u32 = 20;
const UNARY: u32 = 11;

struct Writer<'a> {
    s: &'a Script<'a>,
    world: &'a World<'a>,
    lines: Vec<String>,
    notes: Vec<String>,
    /// The call that is a statement of its own.
    statement: Option<Id>,
}
type Hint = Option<&'static str>;

impl Writer<'_> {
    /// loose: only the low 16 bits matter, as in a request to the engine.
    fn constant(&mut self, v: i64, kind: Hint, loose: bool) -> String {
        let w = v & 0xffff;
        let kind = kind.unwrap_or("");
        if kind == "~message" {
            return format!("~{}", self.constant(!v & 0xffff, Some("message"), false));
        }
        if matches!(kind, "actor" | "choice" | "script" | "object")
            && (v == -1 || loose && w == 0xffff)
        {
            return "NONE".into();
        }
        if v < 0 && !loose {
            return v.to_string();
        }
        let catalogue = &self.world.catalogue;
        let named = match kind {
            "message" => &catalogue.texts,
            "keyword" => &catalogue.keywords,
            "conversation" => &catalogue.conversations,
            "type" => &catalogue.kinds,
            _ => {
                return match kind {
                    "events" => events(w),
                    "mask" if loose && w >= 0x8000 => format!("~{}", hex(!w & 0xffff)),
                    "flags" | "flagmask" => flags(w, kind == "flagmask"),
                    "story" => API.story.get(&w).cloned().unwrap_or(hex(w)),
                    "sound" => API.sound.get(&w).cloned().unwrap_or(hex(w)),
                    "scene" => self.world.scene_names.get(&w).cloned().unwrap_or(hex(w)),
                    "owner" if !self.world.objects.contains_key(&(w as u32)) => v.to_string(),
                    "object" | "owner" => self.world.object_name(w),
                    "script" => match self.world.names.get(w as usize) {
                        Some(name) => format!("SCRIPT.{name}"),
                        None => hex(w),
                    },
                    "hex" | "mask" => hex(w),
                    "signed" if loose => (w as u16 as i16).to_string(),
                    _ if v < 0x1000 => v.to_string(),
                    _ => hex(v),
                };
            }
        };
        let Some((name, note)) = named.get(&w) else {
            return hex(w);
        };
        if !note.is_empty() && !self.notes.contains(note) {
            self.notes.push(note.clone())
        }
        name.clone()
    }
    fn join(&mut self, op: &str, a: Id, b: Id, kind: Hint) -> (String, u32) {
        let own = strength(op);
        let (mut x, p) = self.expr(a, kind, false);
        let (mut y, q) = self.expr(b, kind, false);
        if p < own || p == 3 && own == 3 {
            x = format!("({x})")
        }
        if q < own || q == own && (!matches!(op, "|" | "&" | "+" | "and" | "or") || p == 3) {
            y = format!("({y})")
        }
        (format!("{x} {op} {y}"), own)
    }
    fn kind_of(&self, e: Id) -> Hint {
        match self.s.t[e].kind {
            Kind::Var(v) => self.s.vars[v].kind,
            Kind::Temp(_, value) => self.kind_of(value),
            Kind::Call(Target::Service(i)) => API.services[&i].ret,
            Kind::Bin("&") => self.kind_of(self.s.t[e].a[0]),
            _ => None,
        }
    }
    fn plain(&mut self, e: Id) -> String {
        self.expr(e, None, false).0
    }
    /// The text, and how strongly it holds together.
    fn expr(&mut self, e: Id, kind: Hint, loose: bool) -> (String, u32) {
        let s = self.s;
        let node = &s.t[e];
        let a = &node.a;
        let text = match node.kind {
            Kind::Const(v) => {
                let text = self.constant(v, kind, loose);
                let p = match () {
                    _ if text.contains(" | ") => 4,
                    _ if text.starts_with(['-', '~']) => UNARY,
                    _ => ATOM,
                };
                return (text, p);
            }
            Kind::True => "true".into(),
            Kind::False => "false".into(),
            Kind::Var(v) => s.vars[v].name.clone().unwrap(),
            Kind::Temp(n, _) => format!("t{n}"),
            Kind::Param(f, i) => s.funcs[f].params[i].clone(),
            Kind::Mem(at, width) => match (API.memory.get(&(at, width)), width) {
                (Some(name), _) => name.to_string(),
                (None, Width::Byte) => format!("peek(0x{at:04X})"),
                (None, Width::Word) => format!("peek16(0x{at:04X})"),
                (None, Width::SignedByte) => format!("s8(peek(0x{at:04X}))"),
            },
            Kind::Wrap(name) => format!("{name}({})", self.plain(a[0])),
            Kind::Flag => format!("flag({})", self.plain(a[0])),
            Kind::Not => {
                let (text, p) = self.expr(a[0], None, false);
                let text = if p >= UNARY {
                    text
                } else {
                    format!("({text})")
                };
                return (format!("not {text}"), UNARY);
            }
            Kind::Un(op) => {
                let hint = (op == "~").then_some("hex");
                let (text, p) = self.expr(a[0], hint, false);
                let text = if p > UNARY { text } else { format!("({text})") };
                return (format!("{op}{text}"), UNARY);
            }
            Kind::Cmp(op) => {
                let zero = a.iter().any(|&x| s.t.known(x) == Some(0));
                let hint = self.kind_of(a[0]).or_else(|| self.kind_of(a[1]));
                let hint = hint.filter(|hint| match *hint {
                    "events" => true,
                    _ if s.t[a[0]].kind == Kind::Bin("&") => false,
                    "object" | "owner" | "message" => !zero,
                    "actor" | "choice" | "type" | "scene" => true,
                    _ => false,
                });
                return self.join(op, a[0], a[1], hint);
            }
            Kind::And => return self.join("and", a[0], a[1], None),
            Kind::Or => return self.join("or", a[0], a[1], None),
            Kind::Bin(op) => {
                let hint = matches!(op, "&" | "|" | "~").then(|| {
                    let kinds = [self.kind_of(a[0]), self.kind_of(a[1])];
                    let mut hints = ["events", "flags"].into_iter();
                    hints.find(|k| kinds.contains(&Some(k))).unwrap_or("hex")
                });
                return self.join(op, a[0], a[1], hint);
            }
            Kind::Call(Target::Service(i)) => self.service(e, &API.services[&i]),
            Kind::Call(Target::Lib(name)) => format!("{name}({})", self.args(a, &[], true)),
            Kind::Call(Target::Sub(f)) => {
                let vars = s.funcs[f].param_vars.iter();
                let kinds: Vec<_> = vars.map(|v| s.vars[(*v)?].kind).collect();
                format!("{}({})", s.funcs[f].name, self.args(a, &kinds, false))
            }
            Kind::Call(Target::Script(i)) => {
                let world = self.world;
                let args = self.args(a, &world.kinds[i], true);
                format!("{}({args})", world.names[i])
            }
        };
        (text, ATOM)
    }
    fn args(&mut self, items: &[Id], kinds: &[Hint], loose: bool) -> String {
        let mut out = vec![];
        for (i, &x) in items.iter().enumerate() {
            let kind = kinds.get(i).copied().flatten();
            out.push(self.expr(x, kind, loose).0)
        }
        out.join(", ")
    }
    fn service(&mut self, e: Id, service: &Service) -> String {
        let a = &self.s.t[e].a;
        if service.name == "wait"
            && let Some(mask) = self.s.t.known(a[0])
        {
            if mask == 1 && self.statement == Some(e) {
                return format!("sleep({})", self.plain(a[1]));
            }
            if mask & 1 == 0 && self.s.t.known(a[1]) == Some(0) {
                return format!("wait({})", self.expr(a[0], Some("events"), false).0);
            }
        }
        let kinds: Vec<_> = service.kinds.iter().map(|k| Some(*k)).collect();
        format!("{}({})", service.name, self.args(a, &kinds, true))
    }
    fn emit(&mut self, depth: usize, mut line: String) {
        if !self.notes.is_empty() {
            line += "  -- ";
            line += &self.notes.join("; ");
            self.notes.clear()
        }
        self.lines.push("  ".repeat(depth) + &line)
    }
    fn body(&mut self, stmts: &[Sid], depth: usize) {
        for &i in stmts {
            let s = self.s;
            let x = &s.stmts[i];
            let name = |v: usize| s.vars[v].name.clone().unwrap();
            match &x.kind {
                Do::Local(v) => {
                    let value = match (x.zero, s.vars[*v].truth) {
                        (false, _) => "",
                        (_, true) => " = false",
                        (_, false) => " = 0",
                    };
                    self.emit(depth, format!("local {}{value}", name(*v)))
                }
                Do::Assign(v) => {
                    let value = self.expr(x.e.unwrap(), s.vars[*v].kind, false).0;
                    let local = if x.local { "local " } else { "" };
                    self.emit(depth, format!("{local}{} = {value}", name(*v)))
                }
                Do::Temp(n) => {
                    let value = self.plain(x.e.unwrap());
                    let name = n.map_or("_".into(), |n| format!("t{n}"));
                    self.emit(depth, format!("local {name} = {value}"))
                }
                Do::Call => {
                    let e = x.e.unwrap();
                    self.statement = Some(e);
                    let text = self.plain(e);
                    let call = matches!(s.t[e].kind, Kind::Call(_));
                    let start = if call { "" } else { "local _ = " };
                    self.emit(depth, format!("{start}{text}"))
                }
                Do::Poke(at, width) => {
                    let value = self.plain(x.e.unwrap());
                    let line = match API.memory.get(&(*at, *width)) {
                        Some(name) => format!("{name} = {value}"),
                        None if *width == Width::Word => format!("poke16(0x{at:04X}, {value})"),
                        None => format!("poke(0x{at:04X}, {value})"),
                    };
                    self.emit(depth, line)
                }
                Do::If => self.branches(i, depth),
                Do::Loop | Do::While => {
                    let test = x.e.map_or("true".into(), |e| self.plain(e));
                    self.emit(depth, format!("while {test} do"));
                    self.body(&x.body, depth + 1);
                    self.emit(depth, "end".into())
                }
                Do::Repeat => {
                    self.emit(depth, "repeat".into());
                    self.body(&x.body, depth + 1);
                    let test = self.plain(x.e.unwrap());
                    self.emit(depth, format!("until {test}"))
                }
                Do::For(v) => {
                    let line = if x.used {
                        format!("for {} = {}, 1, -1 do", name(*v), x.start)
                    } else {
                        format!("for _ = 1, {} do", x.start)
                    };
                    self.emit(depth, line);
                    self.body(&x.body, depth + 1);
                    self.emit(depth, "end".into())
                }
                Do::Break => self.emit(depth, "break".into()),
                Do::Goto(name) => self.emit(depth, format!("goto {name}")),
                Do::Label(name) => self.emit(depth, format!("::{name}::")),
                Do::Return => {
                    let value = x.e.map(|e| format!(" {}", self.plain(e)));
                    self.emit(depth, format!("return{}", value.unwrap_or_default()))
                }
                Do::Finish => {
                    let value = x.e.map(|e| self.plain(e)).unwrap_or_default();
                    self.emit(depth, format!("finish({value})"))
                }
            }
        }
    }
    fn branches(&mut self, mut i: Sid, depth: usize) {
        let mut word = "if";
        loop {
            let x = &self.s.stmts[i];
            let test = self.plain(x.e.unwrap());
            self.emit(depth, format!("{word} {test} then"));
            self.body(&x.body, depth + 1);
            word = "elseif";
            match x.other[..] {
                [] => break,
                [next] if self.s.stmts[next].kind == Do::If => i = next,
                _ => {
                    self.emit(depth, "else".into());
                    self.body(&x.other, depth + 1);
                    break;
                }
            }
        }
        self.emit(depth, "end".into())
    }
    /// A return at the end of a function says nothing.
    fn trim(&mut self) {
        if self
            .lines
            .last()
            .is_some_and(|line| line.trim() == "return")
        {
            self.lines.pop();
        }
    }
}

fn events(w: i64) -> String {
    if w == 0 {
        return "0".into();
    }
    let mut names: Vec<_> = API.events.iter().filter(|(bit, _)| w & bit != 0).collect();
    let rest = names.iter().fold(w, |w, (bit, _)| w & !bit);
    let spell = w & 0x600 == 0x600 && w & 0x80 == 0;
    if spell {
        names.retain(|(_, name)| !matches!(*name, "OPEN" | "CLOSE"))
    }
    let mut names: Vec<String> = names.iter().map(|(_, name)| name.to_string()).collect();
    if spell {
        names.push("CAST_SPELL".into())
    }
    if rest != 0 {
        names.push(hex(rest))
    }
    names.join(" | ")
}
fn flags(w: i64, mask: bool) -> String {
    let clear = mask && w.count_ones() > 8;
    let bits = if clear { !w & 0xffff } else { w };
    let named = API.actor.iter().filter(|(bit, _)| bits & bit != 0);
    let rest = named.clone().fold(bits, |bits, (bit, _)| bits & !bit);
    let mut names: Vec<_> = named.map(|(_, name)| name.clone()).collect();
    if rest != 0 || names.is_empty() {
        names.push(hex(rest))
    }
    let text = names.join(" | ");
    match (clear, names.len()) {
        (false, _) => text,
        (true, 1) => format!("~{text}"),
        (true, _) => format!("~({text})"),
    }
}

/// Up to six different items, and how many more there are.
fn some(items: &[String]) -> String {
    let mut all: Vec<&str> = vec![];
    for item in items {
        if !all.contains(&&**item) {
            all.push(item)
        }
    }
    let text = all[..all.len().min(6)].join(", ");
    match all.len().saturating_sub(6) {
        0 => text,
        more => format!("{text} and {more} more"),
    }
}
fn scene_list(world: &World, o: u32) -> Option<String> {
    let mut scenes = world.scenes_of.get(&o)?.clone();
    scenes.sort();
    let scenes: Vec<_> = scenes.iter().take(8).map(|x| format!("{x:02X}")).collect();
    Some(scenes.join(", "))
}

fn describe(id: usize, world: &World) -> Vec<String> {
    let mut out = vec![format!("-- Script {id:03X}")];
    let mut by: Vec<(Use, Vec<String>)> = vec![];
    for (kind, i, name) in &world.origin[id] {
        let item = match kind {
            Use::Object => {
                let place = scene_list(world, *i).map(|s| format!(" in scene {s}"));
                world.object_name((*i).into()) + &place.unwrap_or_default()
            }
            Use::Trigger | Use::Spell => name.clone(),
            Use::Conversation => format!("{i:02X} ({name})"),
            Use::Spawn => world.names[*i as usize].clone(),
        };
        match by.iter_mut().find(|(k, _)| k == kind) {
            Some((_, items)) => items.push(item),
            None => by.push((*kind, vec![item])),
        }
    }
    for (kind, items) in by {
        let title = match kind {
            Use::Object => "Behavior of",
            Use::Trigger => "Runs on entering an area of scene",
            Use::Spell => "Spell:",
            Use::Conversation => "Started by conversation",
            Use::Spawn => "Spawned by",
        };
        out.push(format!("-- {title} {}", some(&items)))
    }
    if !world.called[id].is_empty() {
        let names = world.called[id].iter().map(|&i| world.names[i].clone());
        out.push(format!("-- Called by {}", some(&names.collect::<Vec<_>>())))
    }
    if out.len() == 1 {
        out.push("-- No reference to this script has been found.".into())
    }
    out
}

fn source(s: &mut Script, world: &World) -> String {
    let used = shape::jumps(s);
    for f in s.order.clone() {
        let body = std::mem::take(&mut s.funcs[f].body);
        let body = shape::tidy(s, &body, &used);
        s.funcs[f].body = shape::loops(s, &body)
    }
    let jumps = shape::jumps(s);
    let mut shared = vec![];
    for v in 0..s.vars.len() {
        let uses = |f: usize| {
            s.funcs[f].param_vars.contains(&Some(v))
                || s.funcs[f].body.iter().any(|&i| mentions(s, i, v))
        };
        let owners: Vec<_> = s.order.iter().copied().filter(|&f| uses(f)).collect();
        if let [f] = owners[..] {
            if s.funcs[f].param_vars.contains(&Some(v)) {
                continue;
            }
            // A subroutine's variable keeps its value between calls unless set first.
            if f == 0 || first_sets(s, &s.funcs[f].body, v) {
                let mut body = std::mem::take(&mut s.funcs[f].body);
                declare(s, &mut body, v, &jumps);
                s.funcs[f].body = body;
                continue;
            }
        }
        if !owners.is_empty() {
            shared.push(v)
        }
    }
    let s = &*s;
    let mut w = Writer {
        s,
        world,
        lines: describe(s.id, world),
        notes: vec![],
        statement: None,
    };
    let main = &s.funcs[0];
    let name = |v: usize| s.vars[v].name.clone().unwrap();
    w.lines.push(String::new());
    w.lines
        .push(format!("return function({})", main.params.join(", ")));
    // Shared with the local functions, so they are declared ahead of them.
    let ahead = shared.iter().copied();
    let ahead: Vec<_> = ahead
        .filter(|&v| !main.param_vars.contains(&Some(v)))
        .collect();
    if !ahead.is_empty() {
        let names: Vec<_> = ahead.iter().map(|&v| name(v)).collect();
        w.emit(1, format!("local {}", names.join(", ")))
    }
    for v in ahead {
        if s.vars[v].unset {
            let value = if s.vars[v].truth { "false" } else { "0" };
            w.emit(1, format!("{} = {value}", name(v)))
        }
    }
    for f in s.order.iter().filter(|f| **f != 0).map(|&f| &s.funcs[f]) {
        let (mut params, mut taken) = (vec![], vec![]);
        for (v, p) in f.param_vars.iter().zip(&f.params) {
            match v.filter(|v| shared.contains(v)) {
                Some(v) => {
                    params.push(format!("{p}_in"));
                    taken.push(format!("{} = {p}_in", name(v)))
                }
                None => params.push(p.clone()),
            }
        }
        w.emit(
            1,
            format!("local function {}({})", f.name, params.join(", ")),
        );
        for line in taken {
            w.emit(2, line)
        }
        w.body(&f.body, 2);
        w.trim();
        w.emit(1, "end".into());
        w.lines.push(String::new())
    }
    w.body(&main.body, 1);
    w.trim();
    w.lines.push("end".into());
    w.lines.join("\n") + "\n"
}

/// All generated files, by their path below `scripts`.
pub(super) fn files(rom: Rom) -> BTreeMap<String, String> {
    let mut world = World::new(rom);
    let mut scripts: Vec<_> = (0..COUNT).map(|i| Script::new(rom, i)).collect();
    let roots: HashSet<_> = (0..COUNT)
        .filter(|&i| !world.origin[i].is_empty())
        .collect();
    settle(rom, &mut scripts, &roots);
    for s in &mut scripts {
        shape::structure(s)
    }
    names::assign(&mut scripts, &mut world);
    let mut out = BTreeMap::new();
    for s in &mut scripts {
        let path = format!("{}/{}.lua", world.folders[s.id], world.names[s.id]);
        out.insert(path, source(s, &world));
    }
    let texts = [
        ("api/objects.lua", objects(&world)),
        ("api/scenes.lua", scenes(&world)),
        ("text/messages.lua", messages(&world)),
        ("text/keywords.lua", keywords(&world)),
        ("text/names.lua", kinds(&world)),
        ("text/conversations.lua", conversations(&world)),
    ];
    for (path, lines) in texts {
        out.insert(path.into(), lines.join("\n") + "\n");
    }
    out
}

/// A text as a Lua string.
fn literal(rom: Rom, id: u32) -> String {
    let text = rom.text(id).replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{text}\"")
}
/// How each file of texts starts, with an example of changing one.
fn top(example: &str) -> Vec<String> {
    vec![
        "-- Generated by Shadowjog. Change a text here or, better, in mods/:".into(),
        format!("--   {example}"),
    ]
}

fn objects(world: &World) -> Vec<String> {
    let mut lines: Vec<String> = [
        "-- Generated by Shadowjog: permanent records of people, items and doors.",
        "-- The comment gives the script that runs the object and the scenes placing it.",
        "",
        "OBJ = {",
    ]
    .map(String::from)
    .into();
    for (&o, object) in &world.objects {
        let run = world.names.get(object.script).map_or("no script", |s| s);
        let place = scene_list(world, o)
            .map(|s| format!(" in {s}"))
            .unwrap_or_default();
        let saved = if object.state == 0 { ", not saved" } else { "" };
        let name = world.object_name(o.into());
        lines.push(format!(
            "  {} = 0x{o:04X}, -- {run}{place}{saved}",
            &name[4..]
        ))
    }
    lines.push("}".into());
    lines
}
fn scenes(world: &World) -> Vec<String> {
    let mut lines: Vec<String> = [
        "-- Generated by Shadowjog: rooms and streets, named after a sign or the least common thing there.",
        "",
        "SCENE = {",
    ]
    .map(String::from)
    .into();
    for (&x, name) in &world.scene_names {
        let known = world.scenes.contains(&(x as u32));
        let note = if known { "" } else { " -- not a scene" };
        lines.push(format!("  {} = 0x{x:03X},{note}", &name[6..]))
    }
    lines.push("}".into());
    lines
}
fn messages(world: &World) -> Vec<String> {
    let rom = world.rom;
    let mut lines = top("TEXT.not_enough_money = \"You are broke, chummer.\"");
    lines
        .push("-- New names make new messages. \"|\" goes before a word that is a keyword.".into());
    lines.push(String::new());
    for (&i, (name, _)) in &world.catalogue.texts {
        let text = literal(rom, rom.word(0x80d980 + 2 * i as u32));
        lines.push(format!("{name} = text({}, {text})", hex(i)))
    }
    lines
}
fn keywords(world: &World) -> Vec<String> {
    let rom = world.rom;
    let mut lines = top("KEYWORD.shadowland = \"Shadowland BBS\"");
    lines.push(
        "-- What Jake can ask about. The number is what learn_keyword() and the saved game use."
            .into(),
    );
    lines.push(String::new());
    for (&i, (name, _)) in &world.catalogue.keywords {
        let text = literal(rom, rom.word(0x8d8000 + 2 * i as u32));
        lines.push(format!("{name} = keyword({}, {text})", hex(i)))
    }
    lines
}
fn kinds(world: &World) -> Vec<String> {
    let rom = world.rom;
    let mut lines = top("TYPE.matchbox = \"Lighter\"");
    lines.extend(
        [
            "-- Names of people and things, by the kind of actor that spawn() makes. Kinds with",
            "-- the same name share one text, so changing one of them changes them all.",
            "",
        ]
        .map(String::from),
    );
    for (&i, (name, _)) in &world.catalogue.kinds {
        let text = literal(rom, rom.word(0x8cefb0 + 6 * i as u32));
        lines.push(format!("{name} = type_name({}, {text})", hex(i)))
    }
    lines.push(String::new());
    lines.push("-- Jake and those he can hire, in the menus.".into());
    for (i, (_, name)) in world.roster.iter().enumerate() {
        let text = literal(rom, rom.word(0x809705 + 2 * i as u32));
        lines.push(format!("MEMBER.{} = member({i}, {text})", ident(name)))
    }
    lines
}
fn conversations(world: &World) -> Vec<String> {
    let rom = world.rom;
    let all = &world.catalogue;
    let mut lines = top("SPEECH.sassie_greeting = \"Who is this?\"");
    lines.push("-- Every reply, by conversation. Those used more than once are listed where they first occur.".into());
    lines.push(String::new());
    let mut seen = HashSet::new();
    let keyword = |i: u32| all.keywords.get(&i.into()).map(|k| k.0.clone());
    for (&c, replies) in &world.replies {
        let users = world.users[&c].iter().take(4);
        let mut users = users
            .map(|&i| &*world.names[i])
            .collect::<Vec<_>>()
            .join(", ");
        if users.is_empty() {
            users = "no script that has been found".into()
        }
        lines.push(format!("-- Used by {users}"));
        let name = &all.conversations[&c.into()].0;
        lines.push(format!("{name} = {}", hex(c.into())));
        for r in replies {
            let mut notes = vec![];
            if !r.learns.is_empty() {
                let learns = r.learns.iter();
                let learns = learns.map(|&k| keyword(k).unwrap_or(hex(k.into())));
                notes.push(format!("teaches {}", learns.collect::<Vec<_>>().join(", ")))
            }
            if let Some(i) = r.script {
                let name = world.names.get(i).cloned().unwrap_or(hex(i as i64));
                notes.push(format!("runs {name}"))
            }
            let name = &world.speech[&r.said];
            let mut line = if seen.insert(r.said) {
                format!(
                    "{name} = speech(0x{:04X}, {})",
                    r.said,
                    literal(rom, r.said)
                )
            } else {
                let about = match r.tag {
                    0xff => "greeting".into(),
                    0xfe => "talk".into(),
                    0xfd => "anything else".into(),
                    tag => keyword(tag).unwrap(),
                };
                format!("-- {about}: {name}")
            };
            if !notes.is_empty() {
                line += &format!("  -- {}", notes.join("; "))
            }
            lines.push(line)
        }
        lines.push(String::new())
    }
    lines.push("-- Shown by the engine itself.".into());
    let text = literal(rom, 0x7098);
    lines.push(format!(
        "SPEECH.no_saving_with_cortex_bomb = speech(0x7098, {text})"
    ));
    lines
}
