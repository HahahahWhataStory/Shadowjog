//! The cartridge, and what was found out about it by hand. The files in `api`
//! name the services, flags and variables that the scripts use.
use std::{collections::HashMap, sync::LazyLock};

/// The number of behavior scripts.
pub(super) const COUNT: usize = 0x3a8;
pub(super) const KEYWORDS: u32 = 64;

#[derive(Clone, Copy)]
pub(super) struct Rom<'a>(pub &'a [u8]);

impl Rom<'_> {
    fn offset(a: u32) -> usize {
        ((a >> 16 & 31) * 32768 + (a & 32767)) as usize
    }
    pub fn byte(self, a: u32) -> u32 {
        self.0[Self::offset(a)].into()
    }
    pub fn word(self, a: u32) -> u32 {
        let at = Self::offset(a);
        u16::from_le_bytes([self.0[at], self.0[at + 1]]).into()
    }
    /// A text, by its place in the compressed banks.
    pub fn text(self, id: u32) -> String {
        let mut p = (if id < 0x8000 { 0x9d } else { 0x9e }) << 16 | id | 0x8000;
        let (mut out, mut bits, mut left) = (String::new(), 0, 0);
        while out.len() < 2000 {
            let mut node = 0;
            let pair = loop {
                if left == 0 {
                    let at = Self::offset(p);
                    bits = u32::from(u16::from_be_bytes([self.0[at], self.0[at + 1]]));
                    left = 16;
                    p += 2;
                }
                left -= 1;
                let v = self.word(0x9d8000 + node + 2 * (bits >> left & 1));
                if v & 0x8000 != 0 {
                    break v;
                }
                node = v;
            };
            for c in [pair >> 8 & 127, pair & 127] {
                match c {
                    10 => return out,
                    13 => out.push(' '),
                    32.. => out.push(c as u8 as char),
                    _ => {}
                }
            }
        }
        out
    }
    pub fn message(self, i: u32) -> String {
        squeeze(&self.text(self.word(0x80d980 + 2 * i)))
    }
    pub fn keyword(self, i: u32) -> String {
        if i < KEYWORDS {
            squeeze(&self.text(self.word(0x8d8000 + 2 * i)))
        } else {
            String::new()
        }
    }
    pub fn type_name(self, kind: i64) -> String {
        if !(1..0x113).contains(&kind) {
            return String::new();
        }
        match self.word(0x8cefb0 + 6 * kind as u32) {
            0xffff => String::new(),
            id => self.text(id).trim().into(),
        }
    }
    /// Where the bytecode of a script starts, and what it takes and returns.
    pub fn script(self, i: usize) -> u32 {
        let i = i as u32;
        self.byte(0x82d970 + i) << 16 | self.word(0x82dd18 + 2 * i)
    }
    pub fn arguments(self, i: usize) -> usize {
        self.byte(0x82e810 + i as u32) as usize / 2
    }
    pub fn returns(self, i: usize) -> bool {
        self.byte(0x82e468 + i as u32) != 0
    }
}

/// The text with single spaces.
pub(super) fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A Lua name for a text, or nothing if it has no letters or digits.
pub(super) fn title(s: &str) -> String {
    let words: Vec<_> = s
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '\'')
        .map(|w| w.replace('\'', ""))
        .filter(|w| !w.is_empty())
        .collect();
    let name = words.join("_");
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{name}")
    } else {
        name
    }
}
pub(super) fn ident(s: &str) -> String {
    title(s).to_ascii_lowercase()
}
pub(super) fn hex(v: i64) -> String {
    if v < 256 {
        format!("0x{v:02X}")
    } else {
        format!("0x{v:04X}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Width {
    Byte,
    SignedByte,
    Word,
}

pub(super) struct Service {
    pub name: &'static str,
    pub params: Vec<&'static str>,
    pub kinds: Vec<&'static str>,
    pub ret: Option<&'static str>,
    /// It only reads the state of the game.
    pub pure: bool,
}

pub(super) struct Api {
    pub services: HashMap<u32, Service>,
    pub memory: HashMap<(u32, Width), &'static str>,
    pub events: Vec<(i64, &'static str)>,
    pub actor: Vec<(i64, String)>,
    pub story: HashMap<i64, String>,
    pub sound: HashMap<i64, String>,
}

pub(super) static API: LazyLock<Api> = LazyLock::new(Api::read);

fn number(s: &str) -> Option<i64> {
    let s = s.trim().strip_prefix("0x")?;
    let end = s.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(s.len());
    i64::from_str_radix(&s[..end], 16).ok()
}

impl Api {
    fn read() -> Self {
        let mut api = Self {
            services: HashMap::new(),
            memory: HashMap::new(),
            events: vec![],
            actor: vec![],
            story: HashMap::new(),
            sound: HashMap::new(),
        };
        for line in include_str!("api/services.lua").lines() {
            let Some((name, rest)) = line.split_once(" = service(") else {
                continue;
            };
            if name.starts_with('-') {
                continue;
            }
            let call = &rest[..rest.find(')').unwrap()];
            let mut quoted = call.split('"');
            let id = number(quoted.next().unwrap()).unwrap() as u32;
            let params = quoted.next().unwrap_or("");
            let ret = quoted.nth(1).filter(|r| !r.is_empty());
            let params: Vec<_> = params
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .collect();
            let service = Service {
                name,
                params: params
                    .iter()
                    .map(|p| p.split(':').next().unwrap())
                    .collect(),
                kinds: params
                    .iter()
                    .map(|p| p.split(':').nth(1).unwrap_or(p))
                    .collect(),
                ret: ret.map(|r| r.trim_end_matches('?')),
                pure: ret.is_some_and(|r| r.ends_with('?')),
            };
            api.services.insert(id, service);
        }
        for line in include_str!("api/memory.lua").lines() {
            let Some((name, rest)) = line.split_once("= memory(") else {
                continue;
            };
            if !name.starts_with("game.") {
                continue;
            }
            let width = match rest.split('"').nth(1).unwrap() {
                "byte" => Width::Byte,
                "signed byte" => Width::SignedByte,
                _ => Width::Word,
            };
            let key = (number(rest).unwrap() as u32, width);
            api.memory.insert(key, name.trim());
        }
        for line in include_str!("api/constants.lua").lines() {
            if let Some((name, value)) = line.split_once('=')
                && let name = name.trim_end()
                && name.chars().all(|c| c.is_ascii_uppercase() || c == '_')
                && name != "CAST_SPELL"
                && let Some(bit) = number(value)
            {
                api.events.push((bit, name));
            }
        }
        let mut table = "";
        for line in include_str!("api/flags.lua").lines() {
            if let Some((name, _)) = line.split_once(" = {") {
                table = name;
            } else if line.starts_with("  ")
                && let Some((name, value)) = line.split_once('=')
                && let Some(value) = number(value)
            {
                let name = format!("{table}.{}", name.trim());
                match table {
                    "ACTOR" => api.actor.push((value, name)),
                    "STORY" => drop(api.story.insert(value, name)),
                    _ => drop(api.sound.insert(value, name)),
                }
            }
        }
        api
    }
}

/// Counts that remember which came first, for ties.
#[derive(Clone)]
pub(super) struct Counter<T>(Vec<(T, u32)>);
impl<T> Default for Counter<T> {
    fn default() -> Self {
        Self(vec![])
    }
}
impl<T: PartialEq + Clone> Counter<T> {
    pub fn add(&mut self, item: T, n: u32) {
        match self.0.iter_mut().find(|(x, _)| *x == item) {
            Some((_, count)) => *count += n,
            None => self.0.push((item, n)),
        }
    }
    /// The items, the most frequent first.
    pub fn ranked(&self) -> Vec<T> {
        let mut all = self.0.clone();
        all.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        all.into_iter().map(|(x, _)| x).collect()
    }
    pub fn best(&self) -> Option<T> {
        self.ranked().into_iter().next()
    }
}
