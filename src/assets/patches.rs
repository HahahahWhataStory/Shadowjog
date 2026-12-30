//! Portable edits relative to an extracted map. A loose file replaces the
//! embedded patch in full, so reverting a bundled edit is also persistent.
use crate::Result;
use crate::assets::levels::{LAYER, PADDED};
use crate::render::wide::ROWS;
use std::{
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
};
include!(concat!(env!("OUT_DIR"), "/patches.rs"));

pub struct Document {
    pub id: u16,
    pub base: Vec<u16>,
    pub saved: Vec<u16>,
    pub path: PathBuf,
    disk: Option<String>,
}

fn read(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn apply(id: u16, base: &[u16], text: &str) -> Result<Vec<u16>> {
    let mut out = base.to_vec();
    let mut lines = text.lines();
    if lines.next() != Some(&format!("Shadowjog 1 {id:02X}")) {
        return Err("wrong patch version or map".into());
    }
    for (i, line) in lines.enumerate() {
        let mut fields = line.split_whitespace();
        let err = || format!("invalid patch line {}", i + 2);
        let mut number = || fields.next()?.parse::<usize>().ok();
        let layer = number().filter(|&v| v < 2).ok_or_else(err)?;
        let x = number().filter(|&v| v < PADDED).ok_or_else(err)?;
        let y = number().filter(|&v| v < ROWS).ok_or_else(err)?;
        let word = fields.next().ok_or_else(err)?;
        if fields.next().is_some() || word.len() != 4 {
            return Err(err());
        }
        out[layer * LAYER + x * ROWS + y] = u16::from_str_radix(word, 16).map_err(|_| err())?;
    }
    Ok(out)
}

impl Document {
    pub fn open(dir: &Path, id: u16, base: &[u16]) -> Result<Self> {
        let path = dir.join(format!("{id:02X}.patch"));
        let disk = read(&path)?;
        let saved = match disk.as_deref().or_else(|| bundled(id)) {
            Some(text) => apply(id, base, text)?,
            None => base.to_vec(),
        };
        Ok(Self {
            id,
            base: base.to_vec(),
            saved,
            path,
            disk,
        })
    }

    pub fn save(&mut self, map: &[u16]) -> Result {
        let mut text = format!("Shadowjog 1 {:02X}\n", self.id);
        for (i, &word) in map.iter().enumerate() {
            if self.base[i] != word {
                writeln!(
                    text,
                    "{} {} {} {word:04X}",
                    i / LAYER,
                    i % LAYER / ROWS,
                    i % ROWS
                )
                .unwrap();
            }
        }
        if read(&self.path)? != self.disk {
            return Err("Patch changed on disk. Reload the scene first.".into());
        }
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let write = || -> io::Result<()> {
            fs::create_dir_all(self.path.parent().unwrap())?;
            fs::write(&tmp, &text)?;
            fs::rename(&tmp, &self.path)
        };
        write().map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.disk = Some(text);
        self.saved.copy_from_slice(map);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patch_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "shadowjog-patches-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let base = vec![0; 2 * LAYER];
        for id in 0..165 {
            if let Some(text) = bundled(id) {
                apply(id, &base, text).unwrap();
            }
        }
        let mut doc = Document::open(&dir, 9, &base).unwrap();
        let mut map = base.clone();
        map[0] = 0x1234;
        map[LAYER * 2 - 1] = 0xffff;
        doc.save(&map).unwrap();
        assert_eq!(
            fs::read_to_string(&doc.path).unwrap(),
            "Shadowjog 1 09\n0 0 0 1234\n1 113 63 FFFF\n"
        );
        assert_eq!(Document::open(&dir, 9, &base).unwrap().saved, map);
        doc.save(&base).unwrap();
        assert_eq!(Document::open(&dir, 9, &base).unwrap().saved, base);
        fs::write(&doc.path, "external edit").unwrap();
        assert!(doc.save(&map).is_err());
        assert_eq!(fs::read_to_string(&doc.path).unwrap(), "external edit");
        for bad in [
            "2 0 0 1234",
            "1 114 0 1234",
            "1 0 64 0000",
            "1 0 2 xyz!",
            "0 0 0 1234 1234",
        ] {
            assert!(apply(9, &base, &format!("Shadowjog 1 09\n0 0 0 0011\n{bad}\n")).is_err());
        }
        assert!(apply(1, &base, "Shadowjog 1 09\n").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
