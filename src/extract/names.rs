//! Names for scripts, variables, texts and scenes.
use super::{expr::*, rom::*, script::*, world::*};
use std::collections::{HashMap, HashSet};

/// What a result is called when it lands in a variable.
fn result(service: &str) -> &'static str {
    match service {
        "wait" => "event",
        "choose_verb" => "verb",
        "random" | "random_below" => "roll",
        "actor_x" => "x",
        "actor_y" => "y",
        "actor_z" => "z",
        "distance" | "distance_to_player" => "range",
        "get_facing" | "direction_to_player" => "facing",
        "next_enemy" => "enemy",
        "player_actor" => "player",
        "leader_actor" => "leader",
        "pick_party_target"
        | "pick_enemy_target"
        | "nearest_party_target"
        | "pick_target"
        | "pick_target_any"
        | "pick_nearby"
        | "pick_nearby_quietly" => "target",
        "pick_nearby_object" | "actor_object" => "object",
        "aim_at" | "lob_at" | "lob_at_mark" => "flight",
        "shoot" | "player_shoot" | "member_shoot" | "aim_weapon" | "aim_spell" | "explode" => {
            "result"
        }
        "get_state" | "get_object_state" => "state",
        "get_health" => "health",
        "object_count" => "count",
        "get_actor_flags" | "object_flags" => "flags",
        "get_story" => "story",
        "confirm" => "yes",
        "spawn" => "spawned",
        "object_owner" => "owner",
        "object_type" => "kind",
        "choose_phone_number" => "number",
        "player_controls" => "buttons",
        "velocity_x" => "dx",
        "velocity_y" => "dy",
        "velocity_z" => "dz",
        "get_armor" => "armor",
        "story_phase" => "phase",
        "get_strength" => "strength",
        "fights_left" => "fights",
        "scene_entrance" => "entrance",
        _ => "value",
    }
}
/// Labels that say too little to name a variable.
const WEAK: [&str; 14] = [
    "value", "unused", "unused2", "limit", "ticks", "x4", "y4", "z4", "bits", "after", "option",
    "dx", "dy", "dz",
];
fn weak(label: &str) -> bool {
    WEAK.contains(&label)
}
const LUA: [&str; 22] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];
const RESERVED: [&str; 18] = [
    "type", "game", "sleep", "spawn", "call", "u8", "s8", "u16", "s16", "flag", "finish", "peek",
    "poke", "self", "table", "string", "math", "script",
];

/// Names given by hand to scripts that nothing in the cartridge names, and to
/// their parameters.
type Given = HashMap<usize, Vec<&'static str>>;
fn by_hand() -> Given {
    let lines = include_str!("script_names.txt").lines();
    lines
        .filter_map(|line| {
            let mut words = line.split('#').next()?.split_whitespace();
            let id = usize::from_str_radix(words.next()?, 16).unwrap();
            Some((id, words.collect()))
        })
        .collect()
}

/// The calls in a script with the kinds of their arguments, in order.
fn calls(s: &Script) -> Vec<Id> {
    let all = s.order.iter().flat_map(|&f| s.body(f));
    all.flat_map(|i| s.exprs(i))
        .filter(|&e| matches!(s.t[e].kind, Kind::Call(_)))
        .collect()
}

pub(super) fn assign(scripts: &mut [Script], world: &mut World) {
    let given = by_hand();
    let rom = world.rom;
    for s in scripts.iter() {
        for e in calls(s) {
            let args = &s.t[e].a;
            match s.t[e].kind {
                Kind::Call(Target::Script(id)) => world.called[id].push(s.id),
                Kind::Call(Target::Service(id)) => {
                    for (&a, &kind) in args.iter().zip(&API.services[&id].kinds) {
                        if kind == "script"
                            && let Some(v) = s.t.known(a)
                            && (0..COUNT as i64).contains(&v)
                        {
                            let name = rom.type_name(s.t.known(args[0]).unwrap_or(0));
                            world.origin[v as usize].push((Use::Spawn, s.id as u32, name))
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for id in 0..COUNT {
        world.called[id].sort();
        world.called[id].dedup();
        let origin = &world.origin[id];
        let of = |kind: Use| origin.iter().filter(move |o| o.0 == kind);
        let called = !world.called[id].is_empty();
        let (folder, name) = if let Some((_, _, name)) = of(Use::Spell).next() {
            let has = |text| origin.iter().any(|o| o.2.contains(text));
            let end = match () {
                _ if has("cast by Jake") => "_effect",
                _ if has("party") => "_party",
                _ => "",
            };
            let name = ident(name.split(',').next().unwrap());
            ("spells", format!("{name}{end}"))
        } else if of(Use::Object).next().is_some() {
            let mut seen = Counter::default();
            for (_, _, name) in of(Use::Object) {
                seen.add(ident(name), 1)
            }
            ("objects", seen.best().unwrap())
        } else if let Some((_, c, topic)) = of(Use::Conversation).next() {
            let mut topic = ident(topic);
            if topic.is_empty() {
                topic = "topic".into()
            }
            let topic = topic.replace("the_", "").replace("an_", "");
            ("conversations", format!("talk_{c:02x}_{topic}"))
        } else if let Some((_, scene, _)) = of(Use::Trigger).next() {
            ("triggers", format!("scene_{scene:02x}"))
        } else if of(Use::Spawn).next().is_some() {
            let name = of(Use::Spawn).find(|o| !o.2.is_empty());
            let mut name = name.map(|o| ident(&o.2)).unwrap_or_default();
            if name.is_empty() {
                name = "effect".into()
            }
            ("effects", format!("spawned_{name}"))
        } else if called {
            ("shared", String::new())
        } else {
            ("unused", String::new())
        };
        let hand = given.get(&id).map(|g| g[0]);
        let plain = if called { "routine" } else { "unused" };
        let name = hand.unwrap_or(if name.is_empty() { plain } else { &name });
        world.names[id] = format!("{name}_{id:03x}");
        world.folders[id] = folder
    }
    variables(scripts, world, &given);
    speakers(scripts, world);
    catalogue(world)
}

/// Who uses each conversation. Their name goes into the names of its replies and scripts.
fn speakers(scripts: &[Script], world: &mut World) {
    let mut found: HashMap<u32, Vec<usize>> = HashMap::new();
    for s in scripts {
        for e in calls(s) {
            let kinds: Vec<_> = match s.t[e].kind {
                Kind::Call(Target::Service(i)) => {
                    API.services[&i].kinds.iter().map(|k| Some(*k)).collect()
                }
                Kind::Call(Target::Script(i)) => world.kinds[i].clone(),
                _ => continue,
            };
            for (&a, kind) in s.t[e].a.iter().zip(kinds) {
                if kind == Some("conversation")
                    && let Some(c) = s.t.known(a).and_then(|c| u32::try_from(c).ok())
                    && world.replies.contains_key(&c)
                {
                    found.entry(c).or_default().push(s.id)
                }
            }
        }
    }
    for &c in world.replies.keys() {
        let mut ids = found.remove(&c).unwrap_or_default();
        ids.sort_by_key(|&i| (world.folders[i] != "objects", i));
        ids.dedup();
        let name = match ids.first() {
            Some(&i) => world.names[i][..world.names[i].len() - 4].into(),
            None => format!("conversation_{c:02x}"),
        };
        world.speaker.insert(c, name);
        world.users.insert(c, ids);
    }
    for id in 0..COUNT {
        if world.folders[id] == "conversations"
            && let Some(rest) = world.names[id].strip_prefix("talk_")
            && let Some((c, topic)) = rest.split_once('_')
            && c.len() == 2
            && let Ok(c) = u32::from_str_radix(c, 16)
            && world.users.get(&c).is_some_and(|u| !u.is_empty())
        {
            world.names[id] = format!("{}_{topic}", world.speaker[&c])
        }
    }
}

/// Scripts of invisible objects that announce the place.
fn sign(script: usize) -> Option<&'static str> {
    Some(match script {
        0x351 => "grim_reaper_club",
        0x0ed => "sputnik_club",
        0x139 => "tenth_street_station",
        0x13d => "oldtown_station",
        0x13f => "daley_station",
        0x161 => "wastelands_club",
        0x18b => "jagged_nails",
        0x2d3 => "the_cage",
        _ => return None,
    })
}
/// Places known by what happens there.
fn place(scene: u32) -> Option<&'static str> {
    Some(match scene {
        0x003 | 0x012 => "morgue",
        0x0ed => "morgue_ending",
        0x0f0 => "credits",
        _ => return None,
    })
}

fn slug(s: &str) -> String {
    let name = ident(s);
    let mut words = name.trim_matches('_').split('_');
    let mut out = words.next().unwrap().to_string();
    for word in words {
        if out.len() + word.len() + 1 > 48 {
            break;
        }
        out += "_";
        out += word
    }
    if out.is_empty() {
        out = "empty".into()
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'n')
    }
    if LUA.contains(&&*out) {
        out.push('_')
    }
    out
}

/// A text as a quoted note.
fn remark(rom: Rom, id: u32) -> String {
    format!("\"{}\"", squeeze(&rom.text(id)))
}

/// Repeated names get the ID.
fn name_all(
    table: &str,
    texts: impl Iterator<Item = (i64, String)>,
    digits: usize,
    note: impl Fn(i64) -> String,
) -> Names {
    let all: Vec<_> = texts.map(|(i, text)| (i, slug(&text), text)).collect();
    let mut count: HashMap<&str, u32> = HashMap::new();
    for (_, name, _) in &all {
        *count.entry(name).or_default() += 1
    }
    all.iter()
        .map(|(i, name, text)| {
            let full = ident(text).trim_matches('_') == name.trim_matches('_');
            let mut out = format!("{table}.{name}");
            if count[&**name] > 1 {
                out += &format!("_{i:0digits$x}")
            }
            let note = if full || text.is_empty() {
                String::new()
            } else {
                note(*i)
            };
            (*i, (out, note))
        })
        .collect()
}

fn catalogue(world: &mut World) {
    let rom = world.rom;
    let none = |_| String::new();
    let texts = (0..(0x80de48 - 0x80d980) / 2).map(|i| (i.into(), rom.message(i)));
    let mut all = Catalogue {
        texts: name_all("TEXT", texts, 2, |i| {
            remark(rom, rom.word(0x80d980 + 2 * i as u32))
        }),
        keywords: name_all(
            "KEYWORD",
            (0..KEYWORDS).map(|i| (i.into(), rom.keyword(i))),
            2,
            none,
        ),
        kinds: name_all("TYPE", world.kind_names.clone().into_iter(), 3, none),
        conversations: Names::new(),
    };
    let mut taken = HashSet::new();
    for (&c, replies) in &world.replies {
        let speaker = &world.speaker[&c];
        let greeting = replies
            .iter()
            .find(|r| r.tag == 0xff && !rom.text(r.said).trim().is_empty());
        let mut name = format!("CONVERSATION.{speaker}");
        if !world.users[&c].is_empty() {
            name += &format!("_{c:02x}")
        }
        let note = greeting.map(|r| remark(rom, r.said)).unwrap_or_default();
        all.conversations.insert(c.into(), (name, note));
        for r in replies {
            if world.speech.contains_key(&r.said) {
                continue;
            }
            let topic = match r.tag {
                0xff => "greeting".into(),
                0xfe => "talk".into(),
                0xfd => "unknown".into(),
                _ => format!("on_{}", slug(&rom.keyword(r.tag))),
            };
            let mut name = format!("{speaker}_{topic}");
            if rom.text(r.said).trim().is_empty() {
                name = "silence".into()
            }
            if taken.contains(&name) {
                name += &format!("_{c:02x}")
            }
            world.speech.insert(r.said, format!("SPEECH.{name}"));
            taken.insert(name);
        }
    }
    world.catalogue = all;
    let mut popular: HashMap<u32, usize> = HashMap::new();
    for (o, scenes) in &world.scenes_of {
        *popular.entry(world.objects[o].kind).or_default() += scenes.len()
    }
    for x in 0..SCENES {
        let inside = world
            .placed
            .iter()
            .filter(|o| world.scenes_of[o].contains(&x));
        let inside: Vec<_> = inside.map(|o| (*o, &world.objects[o])).collect();
        let best = inside
            .iter()
            .filter(|(_, object)| object.name != "Object")
            .min_by_key(|(o, object)| (popular[&object.kind], *o));
        let what = place(x)
            .or_else(|| inside.iter().find_map(|(_, object)| sign(object.script)))
            .map(String::from)
            .or(best.map(|(_, object)| ident(&object.name)))
            .unwrap_or("scene".into());
        world
            .scene_names
            .insert(x.into(), format!("SCENE.{what}_{x:03x}"));
    }
}

fn variables(scripts: &mut [Script], world: &mut World, given: &Given) {
    let mut labels: Vec<Vec<Option<&'static str>>> = world.kinds.clone();
    for s in scripts.iter_mut() {
        for f in s.order.clone() {
            adopt(s, f)
        }
    }
    for _ in 0..4 {
        for s in scripts.iter_mut() {
            for v in &mut s.vars {
                v.hints = Counter::default();
                v.labels = Counter::default()
            }
            for f in s.order.clone() {
                gather(s, f, world, &labels)
            }
            for v in &mut s.vars {
                v.kind = v.hints.best()
            }
            for (i, v) in s.funcs[0].param_vars.iter().enumerate() {
                if let Some(v) = v.map(|v| &s.vars[v]) {
                    world.kinds[s.id][i] = v.kind;
                    labels[s.id][i] = v.labels.ranked().into_iter().find(|n| !weak(n))
                }
            }
            let named = given.get(&s.id).map_or(&[][..], |g| &g[1..]);
            for (i, p) in named.iter().enumerate() {
                if let Some((_, kind)) = p.split_once(':') {
                    world.kinds[s.id][i] = Some(kind);
                    if let Some(v) = s.funcs[0].param_vars[i] {
                        s.vars[v].kind = Some(kind)
                    }
                }
            }
        }
    }
    for s in scripts {
        let named = given.get(&s.id).map_or(&[][..], |g| &g[1..]);
        choose(s, named)
    }
}

/// Merge "var = parameter" at the top of a body into the parameter list.
fn adopt(s: &mut Script, f: usize) {
    let mut adopted: Vec<Option<usize>> = vec![None; s.takes(f)];
    let body = std::mem::take(&mut s.funcs[f].body);
    let mut keep = vec![];
    for (n, &i) in body.iter().enumerate() {
        if let (Do::Assign(v), Some(e)) = (&s.stmts[i].kind, s.stmts[i].e) {
            let v = *v;
            let wrap = match s.t[e].kind {
                Kind::Wrap(_) => Some(s.t[e].a[0]),
                _ => None,
            };
            let inner = wrap.unwrap_or(e);
            if let Kind::Param(g, at) = s.t[inner].kind
                && g == f
                && adopted[at].is_none()
                && !adopted.contains(&Some(v))
            {
                adopted[at] = Some(v);
                if wrap.is_some() {
                    let Node { lo, hi, .. } = s.t[inner];
                    let var = s.t.value(Kind::Var(v), vec![], (lo, hi));
                    let Node { kind, lo, hi, .. } = s.t[e];
                    s.stmts[i].e = Some(s.t.value(kind, vec![var], (lo, hi)));
                    keep.push(i)
                }
                continue;
            }
            if s.t.known(e).is_some() {
                keep.push(i);
                continue;
            }
        }
        keep.extend(&body[n..]);
        break;
    }
    s.funcs[f].body = keep;
    s.funcs[f].param_vars = adopted
}

/// A value of this kind, under this name, tells something about its variable.
fn note(s: &mut Script, mut e: Id, kind: Option<&'static str>, label: Option<&'static str>) {
    loop {
        e = match s.t[e].kind {
            Kind::Temp(_, value) => value,
            Kind::Wrap(_) => s.t[e].a[0],
            Kind::Bin(_) if kind == Some("events") => s.t[e].a[0],
            _ => break,
        }
    }
    match s.t[e].kind {
        Kind::Call(Target::Sub(f)) if kind == Some("message") => {
            for i in s.body(f) {
                if let (Do::Return, Some(e)) = (&s.stmts[i].kind, s.stmts[i].e) {
                    note(s, e, kind, label)
                }
            }
        }
        // Script 2CF passes the complement of each message number.
        Kind::Un("~") if kind == Some("message") => {
            note(s, s.t[e].a[0], Some("~message"), Some("inverted_text"))
        }
        Kind::Var(v) => {
            if let Some(
                kind @ ("actor" | "object" | "events" | "message" | "script" | "scene" | "type"
                | "mask" | "~message" | "conversation" | "keyword" | "story" | "sound"
                | "flags" | "flagmask" | "owner"),
            ) = kind
            {
                s.vars[v].hints.add(kind, 1)
            }
            if let Some(label) = label {
                s.vars[v].labels.add(label, 1)
            }
        }
        _ => {}
    }
}

fn gather(s: &mut Script, f: usize, world: &World, labels: &[Vec<Option<&'static str>>]) {
    for i in s.body(f) {
        if let (Do::Assign(v), Some(mut e)) = (&s.stmts[i].kind, s.stmts[i].e) {
            let v = *v;
            while let Kind::Wrap(_) = s.t[e].kind {
                e = s.t[e].a[0]
            }
            match s.t[e].kind {
                Kind::Call(Target::Service(id)) => {
                    let service = &API.services[&id];
                    if let Some(kind @ ("actor" | "object" | "events" | "flags" | "owner")) =
                        service.ret
                    {
                        s.vars[v].hints.add(kind, 3)
                    }
                    s.vars[v].labels.add(result(service.name), 5)
                }
                Kind::Var(from) => {
                    if let Some(kind) = s.vars[from].kind {
                        s.vars[v].hints.add(kind, 1)
                    }
                }
                _ => {}
            }
        }
        for e in s.exprs(i) {
            let Kind::Call(target) = s.t[e].kind else {
                continue;
            };
            for (i, a) in s.t[e].a.clone().into_iter().enumerate() {
                match target {
                    Target::Service(id) => {
                        let service = &API.services[&id];
                        note(s, a, Some(service.kinds[i]), Some(service.params[i]))
                    }
                    Target::Script(id) => note(s, a, world.kinds[id][i], labels[id][i]),
                    Target::Sub(g) => {
                        let Some(v) = s.funcs[g].param_vars[i] else {
                            continue;
                        };
                        note(s, a, s.vars[v].kind, None);
                        let inner = match s.t[a].kind {
                            Kind::Wrap(_) => s.t[a].a[0],
                            _ => a,
                        };
                        if let Kind::Var(from) = s.t[inner].kind
                            && let Some(kind) = s.vars[from].kind
                        {
                            s.vars[v].hints.add(kind, 1)
                        }
                    }
                    Target::Lib(_) => {}
                }
            }
        }
    }
}

fn choose(s: &mut Script, given: &[&'static str]) {
    let given: Vec<_> = given.iter().map(|p| p.split(':').next().unwrap()).collect();
    let mut used: HashSet<String> = HashSet::new();
    let mut pick = |name: &str| {
        let reserved = LUA.contains(&name)
            || RESERVED.contains(&name)
            || API.services.values().any(|s| s.name == name);
        let name = format!("{name}{}", if reserved { "_" } else { "" });
        let (mut unique, mut k) = (name.clone(), 2);
        while !used.insert(unique.clone()) {
            unique = format!("{name}{k}");
            k += 1
        }
        unique
    };
    let bodies: Vec<_> = s.order.iter().flat_map(|&f| s.body(f)).collect();
    let main = s.funcs[0].param_vars.clone();
    let mut ordered: Vec<usize> = main.iter().flatten().copied().collect();
    for &f in &s.order {
        ordered.extend(s.funcs[f].param_vars.iter().flatten())
    }
    let mut rest: Vec<_> = (0..s.vars.len()).collect();
    rest.sort_by_key(|&v| (s.vars[v].slot, s.vars[v].width));
    ordered.extend(rest);
    for v in ordered {
        if s.vars[v].name.is_some() {
            continue;
        }
        let at = main.iter().position(|p| *p == Some(v));
        let var = &s.vars[v];
        let label = var.labels.ranked().into_iter().find(|n| !weak(n));
        let name = match at.and_then(|at| given.get(at)) {
            Some(&"self") => None,
            Some(&name) if name != "_" => Some(pick(name)),
            _ if at == Some(0)
                && var.width == 1
                && (var.kind == Some("actor") || var.labels.best().is_none()) =>
            {
                None
            }
            _ => Some(match (label, var.kind) {
                (Some(label), _) => pick(label),
                (None, Some("events")) => pick("event"),
                (None, Some(kind @ ("actor" | "object" | "script" | "scene"))) => pick(kind),
                _ => match at {
                    Some(at) => pick(&format!("arg{}", at + 1)),
                    None => {
                        let steps = bodies.iter().any(|&i| {
                            s.stmts[i].kind == Do::Assign(v) && s.reads(s.stmts[i].e, v) > 0
                        });
                        pick(if steps { "counter" } else { "value" })
                    }
                },
            }),
        };
        s.vars[v].name = Some(name.unwrap_or("self".into()))
    }
    for f in s.order.clone() {
        let live: HashSet<_> = s
            .body(f)
            .into_iter()
            .flat_map(|i| s.exprs(i))
            .filter_map(|e| match s.t[e].kind {
                Kind::Param(g, i) if g == f => Some(i),
                _ => None,
            })
            .collect();
        let adopted = s.funcs[f].param_vars.iter().enumerate();
        // Parameters that are never copied to a variable are used where they stand.
        let mut params: Vec<_> = adopted
            .map(|(i, v)| match (v, given.get(i)) {
                (Some(v), _) => s.vars[*v].name.clone().unwrap(),
                (None, Some(&name)) if f == 0 && name != "_" => name.into(),
                _ if live.contains(&i) => format!("arg{}", i + 1),
                _ => "_".into(),
            })
            .collect();
        while f == 0 && params.last().is_some_and(|p| p == "_") {
            params.pop();
        }
        s.funcs[f].params = params;
        s.funcs[f].name = format!("local_{:03x}", s.funcs[f].entry)
    }
}
