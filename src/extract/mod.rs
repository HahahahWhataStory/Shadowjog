//! Takes all assets out of the original game. It is not needed after that.
//!
//! The behavior scripts become Lua files. Their reachable bytecode is decoded
//! and split into the main body and its local subroutines (`script`). Each basic
//! block is evaluated symbolically (`expr`), and nested statements are rebuilt
//! from the graph of blocks (`shape`). Everything then gets a name (`names`,
//! from what `world` knows) and is written down (`writer`). The files in `api`
//! hold what was found out by hand.
mod expr;
mod names;
mod rom;
mod script;
mod shape;
mod world;
mod writer;

use crate::Result;
use rom::{COUNT, Rom};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path};

const SIZE: usize = 0x100000;
const SHA256: &str = "e6bc0a595d5c7c4bc0bbb61ffe35a70288a77eb78544ed74682d489a9e6f07f4";
/// Command 2 of a set-up list names an interrupt handler. The assets number them.
const HANDLERS: [u32; 4] = [0x81be80, 0x81d436, 0x81decf, 0x81da93];

/// Ask for the cartridge and extract it. False if the player cancelled.
pub(crate) fn select(root: &Path) -> Result<bool> {
    loop {
        let dialog = rfd::FileDialog::new()
            .set_title("Select your Shadowrun (US) ROM")
            .add_filter("Super Nintendo ROM", &["sfc", "smc", "zip"])
            .add_filter("All files", &["*"]);
        let Some(file) = dialog.pick_file() else {
            return Ok(false);
        };
        match read(&file) {
            Ok(rom) => return write(&rom, root).map(|()| true),
            Err(e) => {
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("Shadowjog Modern")
                    .set_description(e)
                    .show();
            }
        }
    }
}
/// Extract this file, without a window.
pub(crate) fn run(file: &Path, root: &Path) -> Result {
    let rom = read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    write(&rom, root)
}

/// RecompLauncher repeats setup on updates, possibly without the original file.
pub(crate) fn prepare(file: Option<&Path>, root: &Path) -> Result {
    // Bump when an extraction change requires players to regenerate assets.
    const VERSION: &str = "1";
    let marker = root.join("version.txt");
    let source = root.join("source.sfc");
    println!("progress 0.01 Checking Shadowrun ROM");
    // Only one cartridge passes read(), so any valid input gives the same assets.
    let saved = read(&source);
    let retained = saved.is_ok();
    let rom = match file {
        Some(path) => read(path).map_err(|e| format!("wrong-input game {e}"))?,
        None => saved.map_err(|_| "wrong-input game Select your US Shadowrun ROM again.")?,
    };
    if retained
        && fs::read_to_string(&marker).is_ok_and(|v| v == VERSION)
        && !crate::assets::needs_setup(root)
    {
        println!("progress 1 Already built");
        return Ok(());
    }

    println!("progress 0.1 Extracting scripts and resources");
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    if marker.try_exists().map_err(|e| e.to_string())? {
        fs::remove_file(&marker).map_err(|e| e.to_string())?;
    }
    if !retained {
        fs::write(&source, &rom).map_err(|e| e.to_string())?;
    }
    write(&rom, root)?;
    fs::write(marker, VERSION).map_err(|e| e.to_string())?;
    println!("progress 1 Ready to play");
    Ok(())
}

fn read(file: &Path) -> Result<Vec<u8>> {
    let input = fs::File::open(file).map_err(|e| e.to_string())?;
    if file
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        let mut archive = zip::ZipArchive::new(input).map_err(|e| e.to_string())?;
        let error = "Choose a ZIP containing one US Shadowrun ROM (.sfc or .smc).";
        let mut index = None;
        for (i, name) in archive.file_names().enumerate() {
            let name = name.map_err(|e| e.to_string())?;
            let Some(ext) = Path::new(name.as_ref()).extension() else {
                continue;
            };
            if ext.eq_ignore_ascii_case("sfc") || ext.eq_ignore_ascii_case("smc") {
                if index.is_some() {
                    return Err(error.into());
                }
                index = Some(i);
            }
        }
        let entry = archive
            .by_index(index.ok_or(error)?)
            .map_err(|e| e.to_string())?;
        return read_rom(entry);
    }
    read_rom(input)
}

fn read_rom(input: impl Read) -> Result<Vec<u8>> {
    let mut data = vec![];
    input
        .take(SIZE as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if format!("{:x}", Sha256::digest(&data)) != SHA256 {
        return Err("Select the US version of Shadowrun for Super Nintendo \
                    without a copier header (1,048,576 bytes)."
            .into());
    }
    Ok(data)
}

fn write(rom: &[u8], root: &Path) -> Result {
    let save = |path: &str, data: &[u8]| -> Result {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap())
            .and_then(|()| fs::write(&path, data))
            .map_err(|e| format!("{}: {e}", path.display()))
    };
    let mut scripts = writer::files(Rom(rom));
    for (name, text) in [
        ("README.md", include_str!("api/README.md")),
        ("api/constants.lua", include_str!("api/constants.lua")),
        ("api/flags.lua", include_str!("api/flags.lua")),
        ("api/services.lua", include_str!("api/services.lua")),
    ] {
        scripts.insert(name.into(), text.into());
    }
    for (name, text) in &scripts {
        save(&format!("scripts/{name}"), text.as_bytes())?
    }
    remove_renamed(&root.join("scripts"), &scripts);
    // The game asks for the cartridge until these three lists exist, so that
    // they come last.
    let mut index = String::new();
    for (name, start, data) in resources(rom) {
        save(&format!("resources/{name}"), &data)?;
        index += &format!("{start} {name} {:x}\n", Sha256::digest(&data))
    }
    save("resources/index.txt", index.as_bytes())?;
    save("tables.txt", include_bytes!("tables.txt"))?;
    save("scripts.txt", sizes(Rom(rom)).as_bytes())
}

/// Generated scripts whose name has changed would be loaded twice.
fn remove_renamed(root: &Path, files: &BTreeMap<String, String>) {
    for folder in [
        "objects",
        "triggers",
        "conversations",
        "spells",
        "shared",
        "effects",
        "unused",
    ] {
        for entry in fs::read_dir(root.join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name
                .strip_suffix(".lua")
                .and_then(|n| n.rsplit_once('_'))
                .is_some_and(|(_, id)| id.len() == 3 && usize::from_str_radix(id, 16).is_ok());
            if id
                && !files.contains_key(&format!("{folder}/{name}"))
                && fs::read_to_string(entry.path()).is_ok_and(|s| s.starts_with("-- Script "))
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// The data between the programs: file name, address and content.
fn resources(rom: &[u8]) -> Vec<(String, u32, Vec<u8>)> {
    let address = |s| u32::from_str_radix(s, 16).unwrap();
    let offset = |a: u32| (((a >> 16) - 128) * 32768 + (a & 32767)) as usize;
    let mut out = vec![];
    for line in include_str!("resources.txt").lines() {
        let mut words = line.split_whitespace();
        let group = words.next().unwrap();
        if group == "#" {
            continue;
        }
        for (i, extent) in words.enumerate() {
            let (start, end) = extent.split_once('-').unwrap();
            let (start, end) = (address(start), address(end));
            let mut data = rom[offset(start)..offset(end)].to_vec();
            if start == 0x9e8000 {
                data.push(0) // The final Huffman pair needs a zero padding byte.
            }
            if matches!(group, "matrix" | "travel" | "city" | "title") {
                number_handlers(&mut data)
            }
            out.push((format!("{group}_{i}.bin"), start, data))
        }
    }
    out
}
fn number_handlers(data: &mut [u8]) {
    for (number, handler) in (1..).zip(HANDLERS) {
        let [low, high, bank, _] = handler.to_le_bytes();
        for at in 0..data.len().saturating_sub(3) {
            if data[at..at + 4] == [2, low, high, bank] {
                data[at + 1..at + 4].copy_from_slice(&[number, 0, 0])
            }
        }
    }
}

/// For each script: bytes of arguments, and of the memory it takes in all.
fn sizes(rom: Rom) -> String {
    let mut out = String::from("# script, argument bytes, bytes of memory\n");
    for i in 0..COUNT {
        let code = rom.script(i);
        let memory = 23 + rom.byte(code) + rom.byte(code + 1);
        let arguments = rom.byte(0x82e810 + i as u32);
        out += &format!("{i:03X} {arguments} {memory}\n")
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupt_handlers_become_numbers() {
        let mut data = vec![7, 2, 0x36, 0xd4, 0x81, 2, 0x36, 0xd4, 0x82];
        number_handlers(&mut data);
        assert_eq!(data, [7, 2, 2, 0, 0, 2, 0x36, 0xd4, 0x82]);
    }

    #[test]
    fn extents_stay_in_their_bank() {
        let all = resources(&vec![0; SIZE]);
        assert_eq!(all.len(), 95);
        assert!(
            all.iter()
                .all(|(_, _, data)| (1..=32768).contains(&data.len()))
        );
    }

    #[test]
    fn only_the_right_cartridge_is_read() {
        let path = std::env::temp_dir().join(format!("shadowjog-rom-{}", std::process::id()));
        fs::write(&path, "something else").unwrap();
        let error = read(&path).unwrap_err();
        fs::remove_file(&path).unwrap();
        assert!(error.contains("US version"), "{error}");
    }
}
