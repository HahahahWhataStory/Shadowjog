//! Assets that `extract` took out of the original. The game names a
//! table and counts from its start. Assets also refer to each other, by a bank
//! and a place in it. A `Place` stands for either.
pub(crate) mod levels;
pub(crate) mod meshes;
mod names;
pub(crate) mod patches;
pub(crate) mod sprites;
pub(crate) mod text;
pub(crate) mod unpack;
pub(crate) mod world;
pub(crate) use names::Asset;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};

pub(crate) fn needs_setup(root: &Path) -> bool {
    ["resources/index.txt", "tables.txt", "scripts.txt"]
        .iter()
        .any(|file| !root.join(file).is_file())
}

/// A place in an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    asset: Asset,
    offset: u32,
}
impl Asset {
    pub(crate) const fn at(self, offset: u32) -> Place {
        Place {
            asset: self,
            offset,
        }
    }
}
impl Place {
    /// Where an asset refers to. Banks below 128 hold the same, but are slow.
    pub(crate) const fn linked(bank: u8, low: u16) -> Self {
        Asset::Linked.at((bank as u32) << 16 | low as u32)
    }
    /// A picture of an actor.
    pub(crate) const fn frame(number: u16) -> Self {
        let frames = if number < 0x8000 {
            Asset::FramesLow
        } else {
            Asset::FramesHigh
        };
        frames.at(number as u32)
    }
    pub(crate) const fn at(self, offset: u32) -> Self {
        self.asset.at(self.offset.wrapping_add(offset))
    }
}
impl From<Asset> for Place {
    fn from(asset: Asset) -> Self {
        asset.at(0)
    }
}
macro_rules! offsets {
    ($($kind:ty)+) => {$(
        impl std::ops::Add<$kind> for Place {
            type Output = Place;
            fn add(self, n: $kind) -> Place {
                self.at(n as u32)
            }
        }
        impl std::ops::Add<$kind> for Asset {
            type Output = Place;
            fn add(self, n: $kind) -> Place {
                self.at(n as u32)
            }
        }
        impl std::ops::AddAssign<$kind> for Place {
            fn add_assign(&mut self, n: $kind) {
                *self = *self + n
            }
        }
    )+};
}
offsets! { i32 u16 u32 usize }

/// What the engine must know about a script before it runs.
pub struct ScriptInfo {
    /// Bytes of its arguments, two for each.
    pub arguments: u16,
    /// Bytes of its variables, stack and return addresses in the original.
    pub memory: u16,
}
fn script_info(text: &str) -> Option<Vec<ScriptInfo>> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .enumerate()
        .map(|(i, line)| {
            let mut words = line.split_whitespace();
            let id = usize::from_str_radix(words.next()?, 16).ok()?;
            let mut number = || words.next()?.parse().ok();
            let (arguments, memory) = (number()?, number()?);
            (id == i).then_some(ScriptInfo { arguments, memory })
        })
        .collect()
}
fn starts(text: &str) -> crate::Result<Vec<u32>> {
    let known: BTreeMap<_, _> = (text.lines())
        .filter_map(|l| l.split_once(' '))
        .map(|(start, name)| (name, u32::from_str_radix(start, 16)))
        .collect();
    let start = |name: &&str| match known.get(name) {
        Some(Ok(start)) => Ok(*start),
        _ => Err(format!(
            "tables.txt does not have {name}. Extract the assets again."
        )),
    };
    Asset::NAMES.iter().map(start).collect()
}
pub struct Catalog {
    groups: BTreeMap<usize, Vec<u8>>,
    /// Where each of `Asset::NAMES` starts.
    starts: Vec<u32>,
    pub script_dir: std::path::PathBuf,
    /// One entry for each script of the original.
    pub scripts: Vec<ScriptInfo>,
}
impl Catalog {
    pub fn load(root: &Path) -> crate::Result<Self> {
        let dir = root.join("resources");
        let index = fs::read_to_string(dir.join("index.txt"))
            .map_err(|e| format!("Missing assets. Run with --extract=ROM first. {e}"))?;
        let mut groups = BTreeMap::new();
        for line in index.lines() {
            let parts: Vec<_> = line.split_whitespace().collect();
            let [key, name, digest] = parts.as_slice() else {
                return Err("invalid resource index".into());
            };
            let base = key.parse().map_err(|_| "invalid resource key")?;
            let data = fs::read(dir.join(name)).map_err(|e| format!("{name} {e}"))?;
            if format!("{:x}", Sha256::digest(&data)) != *digest
                || groups.insert(base, data).is_some()
            {
                return Err(format!("invalid resource {name}"));
            }
        }
        let path = root.join("scripts.txt");
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let scripts = script_info(&text)
            .filter(|s| s.len() == crate::scripts::lua::ORIGINAL_SCRIPTS as usize)
            .ok_or("invalid scripts.txt")?;
        let path = root.join("tables.txt");
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let starts = starts(&text)?;
        Ok(Self {
            groups,
            starts,
            scripts,
            script_dir: root.join("scripts"),
        })
    }
}
#[derive(Clone, Copy)]
pub struct Assets<'a>(pub &'a Arc<Catalog>);
pub fn word(bytes: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([bytes[i], bytes[i + 1]])
}
impl<'a> Assets<'a> {
    /// The bank and place of something, as one asset names another.
    pub(crate) fn link(self, place: impl Into<Place>) -> u32 {
        let Place { asset, offset } = place.into();
        let start = self.0.starts.get(asset as usize).copied().unwrap_or(0);
        start.wrapping_add(offset)
    }
    pub(crate) fn at(self, place: impl Into<Place>) -> &'a [u8] {
        let place = place.into();
        self.find(place)
            .unwrap_or_else(|| panic!("missing resource {place:?}"))
    }
    /// The same for a place that may not exist.
    pub(crate) fn find(self, place: impl Into<Place>) -> Option<&'a [u8]> {
        let key = self.link(place) as usize | 0x808000;
        self.0
            .groups
            .range(..=key)
            .next_back()
            .and_then(|(base, bytes)| bytes.get(key - base..))
            .filter(|slice| !slice.is_empty())
    }
    pub(crate) fn u16(self, a: impl Into<Place>) -> u16 {
        word(self.at(a), 0)
    }
    /// Follow a reference to another asset.
    pub(crate) fn follow(self, a: impl Into<Place>) -> Place {
        let bytes = self.at(a);
        Place::linked(bytes[2], word(bytes, 0))
    }
    pub(crate) fn text(self, place: impl Into<Place>) -> &'a [u8] {
        let s = self.at(place);
        &s[..s.iter().position(|&b| b == 0).unwrap()]
    }
    pub(crate) fn unpack(self, place: impl Into<Place>) -> Vec<u8> {
        let place = place.into();
        let src = self.at(place);
        let size = word(src, 0) as usize;
        let mut raw = 4;
        let mut bits = Bits {
            bytes: &src[word(src, 2) as usize + 2..],
            cursor: 0,
        };
        let mut out = Vec::with_capacity(size);
        // A literal run always precedes the first match. Consecutive matches
        // can omit intervening literal runs. Match offsets are absolute.
        while out.len() < size {
            if out.is_empty() || !bits.one() {
                let n = bits.length();
                out.extend_from_slice(&src[raw..raw + n]);
                raw += n;
                if out.len() >= size {
                    break;
                }
            }
            let width = usize::BITS - out.len().leading_zeros();
            let start = (0..width).fold(0, |v, _| v * 2 + bits.one() as usize);
            let count = bits.length() + 2;
            for i in start..start + count {
                out.push(out[i]);
            }
        }
        assert_eq!(out.len(), size, "invalid expanded size at {place:?}");
        out
    }
}
struct Bits<'a> {
    bytes: &'a [u8],
    cursor: usize,
}
impl Bits<'_> {
    fn one(&mut self) -> bool {
        let i = self.cursor;
        self.cursor += 1;
        self.bytes[i / 8] & (128 >> (i % 8)) != 0
    }
    fn length(&mut self) -> usize {
        let mut value = 1;
        while !self.one() {
            value = value * 2 + self.one() as usize;
        }
        value
    }
}
