//! The debug menu, opened with F2 during play, and the cheats it switches on.
//! Nothing here comes from the original. The switches are not saved, and while
//! they are off the game runs exactly as it does without this file.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::assets::text;
use crate::scripts::dispatch::Service;
use crate::state::roster::{PLAYER, Stat};
use crate::state::save::{PAYLOAD, STRIDE, valid_slot};
use crate::state::tables::TEXT;
use crate::state::{Attribute, Field, POSITION};

const NONE: u16 = 0xffff;
const JAKE: u16 = 0x08b2;
/// Warp targets above the last one with a name are only used by the Matrix.
const LAST_SCENE: u16 = 0x1f1;
const ROWS: usize = 15;
const COLUMNS: u16 = 28;
/// Kinds of object that can be carried, besides weapons and armor.
const CARRIED: [u16; 51] = [
    0x4e, 0x4f, 0x50, 0x51, 0x52, 0x53, 0x72, 0x7b, 0x7c, 0x7e, 0x7f, 0x85, 0x98, 0x9a, 0x9b, 0xa4,
    0xa5, 0xa6, 0xb3, 0xb9, 0xc7, 0xc8, 0xdb, 0xe0, 0xe3, 0xe4, 0xe5, 0xec, 0xef, 0xf0, 0xf1, 0xf2,
    0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xfb, 0xfc, 0xfd, 0xff, 0x101, 0x102, 0x103,
    0x105, 0x108, 0x109, 0x10b,
];
/// Slap patches and grenades are used up one by one.
const STACKED: [u16; 2] = [0x52, 0xb9];
/// The game never lets a pile grow beyond this.
const MOST: u8 = 6;
/// How well the computers with each of the 17 mazes are guarded.
const GUARDS: [u16; 17] = [4, 4, 4, 2, 2, 3, 2, 2, 2, 3, 3, 4, 3, 3, 3, 3, 3];
const FILMS: [(&str, u16); 11] = [
    ("Film 0", 0),
    ("Film 0, mirrored", 0x8000),
    ("Film 1", 1),
    ("Film 1, mirrored", 0x8001),
    ("Film 2", 2),
    ("Film 2, mirrored", 0x8002),
    ("Film 3", 3),
    ("Film 4", 4),
    ("Film 5", 5),
    ("Film 5, mirrored", 0x8005),
    ("Ending and credits", 0x14),
];
const PHONE_NUMBERS: [u16; 7] = [0x4f, 0x50, 0x51, 0x53, 0x54, 0x55, 0x56];
/// Highest values the karma menu sells.
const STATS: [(Attribute, u8); 8] = [
    (Attribute::Body, 20),
    (Attribute::Magic, 20),
    (Attribute::Strength, 6),
    (Attribute::Charisma, 6),
    (Attribute::Firearms, 16),
    (Attribute::Computer, 6),
    (Attribute::Leadership, 6),
    (Attribute::Negotiation, 6),
];
const SPELLS: [Attribute; 6] = [
    Attribute::Powerball,
    Attribute::Heal,
    Attribute::Invisibility,
    Attribute::Armor,
    Attribute::SummonSpirit,
    Attribute::Freeze,
];

#[derive(Clone, Copy)]
enum Cheat {
    Invincible,
    OneHit,
    FreeMagic,
    Ghost,
    Fast,
    Info,
    Meshes,
}
const CHEATS: [(Cheat, &str); 7] = [
    (Cheat::Invincible, "Party cannot be hurt"),
    (Cheat::OneHit, "Enemies fall in one hit"),
    (Cheat::FreeMagic, "Spells cost nothing"),
    (Cheat::Ghost, "Walk through walls"),
    (Cheat::Fast, "Walk twice as fast"),
    (Cheat::Info, "Position in window title"),
    (Cheat::Meshes, "Show surface meshes"),
];

#[derive(Default)]
pub(crate) struct Debug {
    pub invincible: bool,
    pub one_hit: bool,
    pub free_magic: bool,
    pub ghost: bool,
    pub fast: bool,
    pub info: bool,
    pub meshes: bool,
    /// A saved game in memory, apart from the two slots.
    point: Option<Box<[u8; PAYLOAD]>>,
    /// What the last command did, shown in the menu's first line.
    note: String,
    window: u16,
    /// The menu is drawn at once, whatever the settings say.
    pub open: bool,
    /// F2 was pressed in the menu.
    leave: bool,
    /// The scene, a film or the Matrix has been requested.
    warp: bool,
}
impl Debug {
    fn switch(&mut self, cheat: Cheat) -> &mut bool {
        match cheat {
            Cheat::Invincible => &mut self.invincible,
            Cheat::OneHit => &mut self.one_hit,
            Cheat::FreeMagic => &mut self.free_magic,
            Cheat::Ghost => &mut self.ghost,
            Cheat::Fast => &mut self.fast,
            Cheat::Info => &mut self.info,
            Cheat::Meshes => &mut self.meshes,
        }
    }
    fn done(&self) -> bool {
        self.leave || self.warp
    }
}

struct Object {
    id: u16,
    kind: u16,
    script: u16,
    name: String,
}

/// Names and values of the lines `  name = 0x12,` of a table in scripts/api.
fn constants(file: &str, table: &str) -> Vec<(String, u16)> {
    file.lines()
        .skip_while(|l| !l.starts_with(&format!("{table} = {{")))
        .skip(1)
        .take_while(|l| !l.starts_with('}'))
        .filter_map(|l| {
            let (name, value) = l.split_once('=')?;
            let digits = value.trim().strip_prefix("0x")?;
            let end = digits.find(|c: char| !c.is_ascii_hexdigit());
            let value = u16::from_str_radix(&digits[..end.unwrap_or(digits.len())], 16).ok()?;
            Some((name.trim().to_owned(), value))
        })
        .collect()
}
/// `grim_reaper_club_005` as a person would write it, without the number.
fn readable(name: &str, value: u16) -> String {
    let name = name.strip_suffix(&format!("_{value:03x}")).unwrap_or(name);
    let mut name = name.replace('_', " ");
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase()
    }
    name
}
fn strings<const N: usize>(rows: [&str; N]) -> Vec<String> {
    rows.map(str::to_owned).to_vec()
}

impl Game<'_> {
    pub(crate) fn api(&self, path: &str, table: &str) -> Vec<(String, u16)> {
        std::fs::read_to_string(self.rom.0.script_dir.join(path))
            .map(|file| constants(&file, table))
            .unwrap_or_default()
    }
    pub(crate) fn plain_text(&self, id: u16) -> String {
        let text = text::decode(self.rom, id);
        let text = text.into_iter().filter(|c| (32..124).contains(c));
        text.map(char::from).collect()
    }

    /// Show the menu. True if the scene has to be changed before going on.
    pub(crate) fn debug_menu(&mut self) -> Result<bool> {
        // The demo and the first seconds of a new game have no player.
        let player = self.get(Field::Player(0));
        if player >= 0x8000 || self.get(Field::PartyLast(0)) >= 0x8000 {
            self.mark("No debug menu without a player");
            return Ok(false);
        }
        self.mark("Debug menu");
        self.debug.open = true;
        let result = self.with_menu_input(|g| g.debug_window(player));
        self.debug.open = false;
        result
    }
    fn debug_window(&mut self, player: u16) -> Result<bool> {
        if self.get(Field::AimingWeapon(0)) | self.get(Field::AimingSpell(0)) != 0 {
            self.set(Field::AimingWeapon(0), 0);
            self.set(Field::AimingSpell(0), 0);
            self.set_pose(player as u32, 0)?
        }
        self.hide_cursor()?;
        self.close_messages()?;
        self.debug.note.clear();
        (self.debug.leave, self.debug.warp) = (false, false);
        self.debug.window = self.window(1, 4, COLUMNS, ROWS as u16 + 5)?;
        self.debug_main()?;
        self.mark("Debug menu closed");
        if self.debug.warp {
            return Ok(true);
        }
        let window = self.debug.window;
        self.close_window(window)?;
        self.controller_edges()?;
        Ok(false)
    }
    fn debug_main(&mut self) -> Result {
        let mut row = 0;
        loop {
            let point = if self.debug.point.is_some() {
                "Return to that point"
            } else {
                "(no point remembered)"
            };
            let rows = strings([
                "Warp to a scene",
                "Warp to a scene number",
                "Cheats",
                "Party",
                "Items",
                "Story",
                "Defeat all enemies here",
                "Matrix, films and sound",
                "Save and karma menu",
                "Load slot 1",
                "Load slot 2",
                "Remember this point",
                point,
            ]);
            let Some(choice) = self.pick("Debug menu", &rows, row)? else {
                return Ok(());
            };
            row = choice;
            match row {
                0 => self.debug_scenes()?,
                1 => {
                    let scene = self.get(Field::Scene(0));
                    if let Some(scene) = self.edit("Scene number", scene, LAST_SCENE)? {
                        self.warp(scene)?
                    }
                }
                2 => self.debug_cheats()?,
                3 => self.debug_party()?,
                4 => self.debug_items()?,
                5 => self.debug_story()?,
                6 => {
                    let count = self.defeat_enemies()?;
                    self.note(format!("Enemies defeated: {count}"))
                }
                7 => self.debug_stage()?,
                8 => self.prompt(Service::SaveMenu)?,
                9 | 10 => self.debug_load(row - 9)?,
                11 => {
                    let image = self.devices.save_image();
                    self.debug.point = Some(Box::new(image));
                    self.note("Point remembered".into())
                }
                _ => {
                    if let Some(image) = self.debug.point.clone() {
                        self.devices.load_image(&image);
                        self.resume()?
                    }
                }
            }
            if self.debug.done() {
                return Ok(());
            }
        }
    }
    fn note(&mut self, text: String) {
        self.mark(&format!("Debug: {text}"));
        self.debug.note = text
    }

    /// Leave through the main loop's own scene change.
    fn request_scene(&mut self, request: u16) -> Result {
        // Scripts of this scene may have left windows open, and end here.
        loop {
            let top = self.get(Field::TopWindow(0));
            if top >= 0x8000 {
                break;
            }
            self.close_window(top)?
        }
        self.set(Field::SceneRequest(0), request);
        self.debug.warp = true;
        Ok(())
    }
    fn warp(&mut self, scene: u16) -> Result {
        self.note(format!("Warp to ${scene:03X}"));
        self.set(Field::Scene(0), scene);
        self.request_scene(0x7fff)
    }
    fn debug_scenes(&mut self) -> Result {
        let scenes = self.api("api/scenes.lua", "SCENE");
        let rows: Vec<_> = scenes
            .iter()
            .map(|(name, id)| format!("{id:03X} {}", readable(name, *id)))
            .collect();
        let here = self.get(Field::Scene(0));
        let row = scenes.iter().position(|s| s.1 == here).unwrap_or(0);
        if let Some(row) = self.pick("Scenes", &rows, row)? {
            self.warp(scenes[row].1)?
        }
        Ok(())
    }

    fn debug_load(&mut self, slot: usize) -> Result {
        let data: Vec<_> = (0..STRIDE)
            .map(|i| self.devices.save_byte(slot * STRIDE + i))
            .collect();
        if !valid_slot(&data) {
            self.note(format!("Slot {} is empty", slot + 1));
            return Ok(());
        }
        self.load_slot(slot)?;
        self.note(format!("Loaded slot {}", slot + 1));
        self.resume()
    }
    /// Start the engine again with the saved game just put into memory.
    fn resume(&mut self) -> Result {
        let scene = self.get(Field::Scene(0));
        self.set(Field::CountdownSeconds(0), NONE);
        self.blank()?;
        self.init_engine()?;
        self.warp(scene)
    }

    fn debug_cheats(&mut self) -> Result {
        let mut row = 0;
        loop {
            let rows = CHEATS.map(|(cheat, name)| {
                let on = *self.debug.switch(cheat);
                format!("{} {name}", if on { "ON" } else { "off" })
            });
            let Some(choice) = self.pick("Cheats", &rows, row)? else {
                return Ok(());
            };
            row = choice;
            let (cheat, name) = CHEATS[row];
            let switch = self.debug.switch(cheat);
            *switch = !*switch;
            let on = if *switch { "on" } else { "off" };
            self.mark(&format!("Debug: {name}: {on}"));
            if matches!(cheat, Cheat::Info) {
                self.host.title(None)
            }
            if matches!(cheat, Cheat::Meshes) {
                // Whatever is on takes the place of the last effect.
                self.devices.change_map(|m| m.effect = None)
            }
        }
    }

    fn debug_party(&mut self) -> Result {
        let mut row = 0;
        loop {
            let rows = strings([
                "Restore health and magic",
                "Add 10000 nuyen",
                "Add 50 karma",
                "Best stats and skills",
                "All spells at rank 6",
                "All cyberware",
                "Hire a runner",
            ]);
            let Some(choice) = self.pick("Party", &rows, row)? else {
                return Ok(());
            };
            row = choice;
            match row {
                0 => self.note("Party restored".into()),
                1 => {
                    self.set(Field::Argument(0), 10_000);
                    self.small_service(Service::Earn, 10_000, 0)?;
                    let [low, high] =
                        [Field::MoneyLow(0), Field::MoneyHigh(0)].map(|p| self.get(p) as u32);
                    self.note(format!("Nuyen: {}", high << 16 | low))
                }
                2 => {
                    // Counted in eighths.
                    let karma = self.get(Field::Karma(0)).saturating_add(50 * 8);
                    self.set(Field::Karma(0), karma);
                    self.note(format!("Karma: {}", karma / 8))
                }
                3 => {
                    for (stat, best) in STATS {
                        self.set_attribute(stat, best)
                    }
                    // Each point of body brings ten of health.
                    self.set_attribute(Attribute::MaxHealth, 200);
                    self.note("Best stats".into())
                }
                4 => {
                    for spell in SPELLS {
                        self.set_attribute(spell, 6)
                    }
                    self.note("All spells".into())
                }
                5 => {
                    if self.attribute(Attribute::DermalArmor) == 0 {
                        self.set_attribute(Attribute::DermalArmor, 1);
                        let player = self.get(Field::Player(0)) as u32;
                        let armor = self.get(Field::Armor(player)).wrapping_add(2);
                        self.set(Field::Armor(player), armor)
                    }
                    self.set_attribute(Attribute::WiredReflexes, 0xff);
                    self.note("All cyberware".into())
                }
                _ => self.debug_hire()?,
            }
            if self.debug.done() {
                return Ok(());
            }
            if matches!(row, 0 | 3) {
                self.restore_party();
                self.draw_windows()?
            }
        }
    }
    fn debug_hire(&mut self) -> Result {
        // The first of the 13 is Jake.
        let runners: Vec<u16> = (1..13)
            .map(|i| self.rom.u16(Asset::MemberObjects + 2 * i))
            .collect();
        let rows: Vec<_> = (1..13)
            .filter_map(|i| text::id(self.rom, text::MEMBERS, i))
            .map(|id| self.plain_text(id))
            .collect();
        let Some(row) = self.pick("Hire a runner", &rows, 0)? else {
            return Ok(());
        };
        let object = runners[row];
        let last = self.get(Field::PartyLast(0));
        if (0..=last)
            .step_by(2)
            .any(|i| self.get(Field::MemberObject(i as u32)) == object)
        {
            self.note("Already in the party".into());
            return Ok(());
        }
        if last >= 6 {
            self.note("The party is full".into());
            return Ok(());
        }
        let record = self.rom.object_record(object);
        if record.present() && record.quantity(self) == 0 {
            let member = self.member(object);
            let health = self.member_sheet(member, 5).get(self, 0);
            record.set_quantity(self, health)
        }
        // The conversation that hires them sets this. Without it they leave again.
        self.record_service(Service::AddObjectState, object as u32, 0x80);
        // Jetboy's object has no kind. Scripts hire him as a decker.
        let kind = match self.rom.u16(Asset::Objects + 3 + object as usize) {
            0 => 12,
            kind => kind,
        };
        for (i, v) in [kind, 0, 0, 0, 0, object, 99].into_iter().enumerate() {
            self.set(Field::Argument(2 * i as u32), v)
        }
        self.join_party()?;
        self.note(format!("Hired {}", rows[row]));
        Ok(())
    }

    /// One of each thing that can be carried and has a place in saved games.
    fn objects(&self) -> Vec<Object> {
        let mut found: Vec<Object> = vec![];
        for n in 0..1191 {
            let id = n * 7;
            let p = Asset::Objects + id as usize;
            let [kind, script] = [3, 5].map(|i| self.rom.u16(p + i));
            let descriptor = text::TYPES.0 + text::TYPES.1 * kind as usize;
            let flags = self.rom.u16(descriptor + 4);
            let equipment = flags & 0xa300 == 0 && flags & 3 != 0;
            if self.rom.object_record(id).present()
                && (equipment || CARRIED.contains(&kind))
                && !found.iter().any(|o| (o.kind, o.script) == (kind, script))
            {
                let name = self.plain_text(self.rom.u16(descriptor));
                found.push(Object {
                    id,
                    kind,
                    script,
                    name,
                })
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }
    fn debug_items(&mut self) -> Result {
        let objects = self.objects();
        let mut row = 0;
        loop {
            let mut rows = strings(["Everything below"]);
            for o in &objects {
                let owned = self.rom.object_record(o.id).belongs_to(self, JAKE);
                rows.push(format!("{} {}", if owned { "+" } else { "-" }, o.name))
            }
            let Some(choice) = self.pick("Items: + is carried", &rows, row)? else {
                return Ok(());
            };
            row = choice;
            if row == 0 {
                for o in &objects {
                    self.give(o)
                }
                self.note(format!("Items carried: {}", objects.len()));
                continue;
            }
            let object = &objects[row - 1];
            let record = self.rom.object_record(object.id);
            if record.belongs_to(self, JAKE) {
                record.transfer(self, object.id, NONE);
                self.note(format!("Taken away: {}", object.name))
            } else {
                self.give(object);
                self.note(format!("Given: {}", object.name))
            }
            self.wear_armor_again()
        }
    }
    fn give(&mut self, object: &Object) {
        let record = self.rom.object_record(object.id);
        if !record.belongs_to(self, JAKE) {
            record.transfer(self, object.id, JAKE)
        }
        let least = if STACKED.contains(&object.kind) {
            MOST
        } else {
            1
        };
        if record.quantity(self) < least {
            record.set_quantity(self, least)
        }
    }
    /// The armor Jake wore may have been taken away.
    fn wear_armor_again(&mut self) {
        let mut rating = PLAYER.get(self, Stat::Rating);
        if self.attribute(Attribute::DermalArmor) != 0 {
            rating += 2
        }
        let player = self.get(Field::Player(0)) as u32;
        self.set(Field::Armor(player), rating)
    }

    fn debug_story(&mut self) -> Result {
        let mut row = 0;
        loop {
            let rows = strings([
                "Learn all keywords",
                "Learn all phone numbers",
                "Story phase",
                "Story variables",
                "Stop the countdown",
            ]);
            let Some(choice) = self.pick("Story", &rows, row)? else {
                return Ok(());
            };
            row = choice;
            match row {
                0 => {
                    for word in 0..text::KEYWORDS.2 {
                        self.set_keyword(word.into(), word as u8);
                    }
                    self.set_keyword(text::KEYWORDS.2.into(), 255);
                    self.note("All keywords learned".into())
                }
                1 => {
                    for number in PHONE_NUMBERS {
                        self.small_service(Service::AddPhoneNumber, number as u32, 0)?;
                    }
                    self.note("All numbers learned".into())
                }
                2 => {
                    // One bit is set, which selects the objects of a scene.
                    let phase = self.get(Field::StoryPhase(0));
                    let rows: Vec<_> = (1..=7).map(|i| format!("Phase {i}")).collect();
                    let row = phase.trailing_zeros().min(6) as usize;
                    if let Some(row) = self.pick("Story phase", &rows, row)? {
                        self.set(Field::StoryPhase(0), 1 << row);
                        self.note(format!("Phase {}, from the next scene", row + 1))
                    }
                }
                3 => self.debug_variables()?,
                _ => {
                    self.set(Field::CountdownSeconds(0), NONE);
                    self.note("Countdown stopped".into())
                }
            }
            if self.debug.done() {
                return Ok(());
            }
        }
    }
    fn debug_variables(&mut self) -> Result {
        let names = self.api("api/flags.lua", "STORY");
        let mut row = 0;
        loop {
            let mut rows = vec![];
            for i in 0..32u32 {
                let at = 2 * i as u16;
                let name = names.iter().find(|n| n.1 == at);
                let name = name.map_or(format!("Variable {at:02X}"), |n| readable(&n.0, at));
                let value = self.get(Field::StoryBits(2 * i));
                rows.push(format!("{value:04X} {name}"))
            }
            let Some(choice) = self.pick("Story variables", &rows, row)? else {
                return Ok(());
            };
            row = choice;
            let field = Field::StoryBits(2 * row as u32);
            let old = self.get(field);
            if let Some(value) = self.edit(&rows[row][5..], old, NONE)? {
                self.set(field, value);
                self.note(format!("Variable {:02X} is {value:04X}", 2 * row))
            }
            if self.debug.done() {
                return Ok(());
            }
        }
    }

    fn debug_stage(&mut self) -> Result {
        let mut row = 0;
        loop {
            let rows = strings(["Enter a Matrix system", "Play a film", "Music", "Sounds"]);
            let Some(choice) = self.pick("Matrix, films and sound", &rows, row)? else {
                return Ok(());
            };
            row = choice;
            match row {
                0 => {
                    let rows: Vec<_> = (0..GUARDS.len()).map(|i| format!("System {i}")).collect();
                    if let Some(maze) = self.pick("Matrix", &rows, 0)? {
                        self.note(format!("Matrix system {maze}"));
                        let scene = self.get(Field::Scene(0));
                        let arguments = [maze as u16, scene, 0, GUARDS[maze], JAKE];
                        for (i, v) in arguments.into_iter().enumerate() {
                            self.set(Field::Argument(2 * i as u32), v)
                        }
                        self.enter_matrix()?;
                        self.request_scene(0xfffe)?
                    }
                }
                1 => {
                    let rows = strings(FILMS.map(|f| f.0));
                    if let Some(film) = self.pick("Films", &rows, 0)? {
                        self.note(rows[film].clone());
                        self.set(Field::SceneStop(0), 0);
                        self.request_scene(FILMS[film].1)?
                    }
                }
                2 => {
                    let track = self.get(Field::ActiveTrack(0)).min(0xff);
                    if let Some(track) = self.edit("Music", track, 0x1f)? {
                        self.play_music(track)?;
                        self.note(format!("Music {track:02X}"))
                    }
                }
                _ => {
                    let names = self.api("api/flags.lua", "SOUND");
                    let rows: Vec<_> = names
                        .iter()
                        .map(|(name, id)| format!("{id:02X} {}", readable(name, *id)))
                        .collect();
                    let mut row = 0;
                    while let Some(choice) = self.pick("Sounds", &rows, row)? {
                        row = choice;
                        self.sound_effect(names[row].1, 255, NONE, 255)?
                    }
                }
            }
            if self.debug.done() {
                return Ok(());
            }
        }
    }

    /// Where the player is, for the window's title.
    pub(crate) fn debug_info(&mut self) {
        let scene = self.get(Field::Scene(0));
        let player = self.get(Field::Player(0)) as u32;
        let place = if player < 0x8000 {
            let [x, y, z] = POSITION.map(|p| self.get(p(player)) / 4);
            format!("{x}, {y}, {z}")
        } else {
            "no player".into()
        };
        let enemies = self.get(Field::LastEnemy(0)).wrapping_add(2) / 2;
        let phase = self.get(Field::StoryPhase(0)).trailing_zeros() + 1;
        let title = format!(
            "Shadowjog  |  scene {scene:03X}  at {place}  phase {phase}  enemies {enemies}  frame {}",
            self.host.time()
        );
        self.host.title(Some(title))
    }

    fn write(&mut self, x: u16, y: u16, line: &str) -> Result {
        let window = self.debug.window;
        self.position(window, x, y);
        // A longer line would go on in the next row.
        let mut room = 8 * (COLUMNS - 3 - x);
        let mut length = 0;
        for c in line.bytes() {
            let width = self.letter_width(c);
            if width > room {
                break;
            }
            room -= width;
            TEXT.set(self, length, c);
            length += 1
        }
        TEXT.set(self, length, 0);
        self.print()
    }
    /// Choose a row. Left, right, L and R turn pages. Esc or Select goes back. F2 closes all pages.
    fn pick(&mut self, title: &str, rows: &[String], start: usize) -> Result<Option<usize>> {
        let window = self.debug.window;
        let mut row = start.min(rows.len().saturating_sub(1));
        let mut shown = usize::MAX;
        let mut repeat = 0;
        let pages = rows.len().div_ceil(ROWS);
        loop {
            let page = row / ROWS;
            if page != shown {
                shown = page;
                self.clear_window(window)?;
                let note = std::mem::take(&mut self.debug.note);
                if !note.is_empty() {
                    self.write(0, 0, &note)?
                } else if pages > 1 {
                    self.write(0, 0, &format!("{title}  {}/{pages}", page + 1))?
                } else {
                    self.write(0, 0, title)?
                }
                self.write(0, 1, "Enter confirm    Esc back")?;
                for (i, line) in rows.iter().skip(page * ROWS).take(ROWS).enumerate() {
                    self.write(1, i as u16 + 2, line)?
                }
            }
            self.arrow(row % ROWS, true)?;
            let target = loop {
                let edge = self.next_input()?;
                if self.host.debug_key() {
                    self.debug.leave = true;
                    return Ok(None);
                }
                if edge & 0x2000 != 0 {
                    return Ok(None);
                }
                if edge & 0xd0c0 != 0 && !rows.is_empty() {
                    return Ok(Some(row));
                }
                let held = self.get(Field::Held(0)) & 0xf30;
                repeat = if held == 0 { 0 } else { (repeat + 1).min(20) };
                let keys = if repeat >= 20 { held } else { edge };
                let last = rows.len().saturating_sub(1);
                let target = if keys & 0x400 != 0 {
                    if row < last { row + 1 } else { 0 }
                } else if keys & 0x800 != 0 {
                    row.checked_sub(1).unwrap_or(last)
                } else if keys & 0x110 != 0 {
                    (row + ROWS).min(last)
                } else if keys & 0x220 != 0 {
                    row.saturating_sub(ROWS)
                } else {
                    row
                };
                if target != row {
                    break target;
                }
            };
            self.arrow(row % ROWS, false)?;
            row = target
        }
    }
    /// The arrow the game's own lists have.
    fn arrow(&mut self, row: usize, show: bool) -> Result {
        let window = self.debug.window;
        self.position(window, 0, row as u16 + 2);
        self.label(if show { 0x70b4 } else { 0x70bd })
    }
    /// Change a number digit by digit. None if it is left alone.
    fn edit(&mut self, title: &str, value: u16, most: u16) -> Result<Option<u16>> {
        let window = self.debug.window;
        let digits = (most.ilog2() / 4 + 1) as u16;
        let mut value = value.min(most);
        let mut digit = 0;
        self.clear_window(window)?;
        self.write(0, 0, title)?;
        self.write(0, 7, "Up, down: change")?;
        self.write(0, 8, "Left, right: next digit")?;
        self.write(0, 9, "Enter confirm    Esc back")?;
        // Only what changes is drawn again, to keep up with quick presses.
        let mut shown = [None; 4];
        loop {
            for i in 0..digits {
                let now = Some((value >> (4 * i) & 15, i == digit));
                let old = std::mem::replace(&mut shown[i as usize], now);
                let (Some((v, chosen)), x) = (now, 2 * (digits - i)) else {
                    continue;
                };
                if old.map(|o| o.0) != Some(v) {
                    self.write(x, 3, &format!("{v:X}"))?
                }
                if old.map(|o| o.1) != Some(chosen) {
                    self.write(x, 4, if chosen { "^" } else { " " })?
                }
            }
            loop {
                let edge = self.next_input()?;
                if self.host.debug_key() {
                    self.debug.leave = true;
                    return Ok(None);
                }
                if edge & 0x2000 != 0 {
                    return Ok(None);
                }
                if edge & 0xd0c0 != 0 {
                    return Ok(Some(value));
                }
                let step = 1 << (4 * digit);
                match edge & 0xf00 {
                    0x800 => value = value.saturating_add(step).min(most),
                    0x400 => value = value.saturating_sub(step),
                    0x200 => digit = (digit + 1) % digits,
                    0x100 => digit = (digit + digits - 1) % digits,
                    _ => continue,
                }
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::input::Rumble;

    #[test]
    #[ignore = "needs ROM assets"]
    fn lists_have_names() {
        let g = crate::test_game(usize::MAX);
        let scenes = g.api("api/scenes.lua", "SCENE");
        assert_eq!(scenes.len(), 477);
        assert!(scenes.iter().enumerate().all(|(i, s)| s.1 == i as u16));
        assert_eq!(readable(&scenes[5].0, 5), "Grim reaper club");
        assert_eq!(g.api("api/flags.lua", "STORY").len(), 26);
        assert_eq!(g.api("api/flags.lua", "SOUND").len(), 26);

        let objects = g.objects();
        assert!(objects.iter().all(|o| !o.name.is_empty()));
        assert!(objects.iter().any(|o| o.id == 0x08ce));
        for kind in CARRIED {
            assert!(objects.iter().any(|o| o.kind == kind), "{kind:X}")
        }
        // Everything is something the inventory would list.
        for o in &objects {
            let flags = crate::test_assets().u16(text::TYPES.0 + 6 * o.kind as usize + 4);
            assert!(flags & 3 < 3, "{}", o.name)
        }
        for number in PHONE_NUMBERS {
            let id = text::id(g.rom, text::MESSAGES, number).unwrap();
            assert!(g.plain_text(id).contains('-'))
        }
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn only_the_player_feels_hits() {
        let mut g = crate::play::controls::tests::club();
        let mut settings = g.host.settings;
        let player = g.get(Field::Player(0)) as u32;
        let other = (0..88)
            .step_by(2)
            .find(|&a| a != player && g.get(Field::Kind(a)) < 0x8000)
            .unwrap();
        g.host.felt.clear();
        for (rumble, actor, felt) in [
            (true, player, 1),
            (true, other, 1),
            (false, player, 1),
            (true, player, 2),
        ] {
            settings.rumble = rumble;
            g.host.set(settings).unwrap();
            let flags = g.get(Field::Flags(actor));
            g.set(Field::Flags(actor), flags | 0x2000);
            g.set(Field::Armor(actor), 50);
            g.damage(actor, 20, NONE).unwrap();
            assert_eq!(g.host.felt.len(), felt);
        }
        assert!(g.host.felt.iter().all(|&f| f == Rumble::Hit));
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn damage_cheats() {
        const FRIEND: u32 = 2;
        const ENEMY: u32 = 4;
        const PLACE: u32 = 6;
        // Health of a party member and an enemy after a hit each.
        let hit = |invincible: bool, one_hit: bool, armor: u16| {
            let mut g = crate::test_game(usize::MAX);
            (g.debug.invincible, g.debug.one_hit) = (invincible, one_hit);
            g.set(Field::Player(0), PLACE as u16);
            g.set(Field::PartyLast(0), 0);
            g.set(Field::PartyActor(0), FRIEND as u16);
            [(FRIEND, 0x89d), (ENEMY, JAKE)].map(|(actor, object)| {
                let record = g.rom.object_record(object);
                record.set_quantity(&mut g, 200);
                g.set(Field::Record(actor), record.0);
                g.set(Field::Flags(actor), 0x2000);
                g.set(Field::Armor(actor), armor);
                g.set(Field::ActorTask(actor), 0);
                g.damage(actor, 20, NONE).unwrap();
                record.quantity(&mut g)
            })
        };
        let hurt = |health: u8| (180..200).contains(&health);
        assert!(hit(false, false, 0).into_iter().all(hurt));
        assert_eq!(hit(false, false, 50), [200, 200]);
        let [friend, enemy] = hit(true, false, 0);
        assert!(friend == 200 && hurt(enemy));
        let [friend, enemy] = hit(false, true, 0);
        assert!(hurt(friend) && enemy == 0);
        // Even through armor.
        assert_eq!(hit(true, true, 50), [200, 0]);
    }
}
