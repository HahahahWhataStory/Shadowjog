//! Behavior scripts lifted to Lua. Each script is a coroutine tied to a task slot
//! (tasks.rs). It yields one request at a time and Rust answers it, so a waiting
//! script or a parent waiting for its child is simply a suspended coroutine.
use crate::state::roster::{PLAYER, Stat};
use crate::state::{Attribute, Field};

use crate::Game;
use crate::Result;
use crate::assets::Assets;
use crate::assets::text::{self, LONGEST};
use crate::scripts::dispatch::ServiceFlow;
use crate::scripts::memory::ScriptMemory;
use crate::scripts::tasks::TASKS;
use mlua::{Function, HookTriggers, Lua, LuaOptions, MultiValue, StdLib, Table, Thread, Value};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

pub const ORIGINAL_SCRIPTS: u16 = 0x3a8;
const LAST_CONVERSATION: u16 = 0x8a;
const RUNTIME: &str = include_str!("runtime.lua");
const VARIABLES: &str = include_str!("variables.lua");
const MAX_ARGUMENTS: usize = 8;
/// Memory of a script without variables, for those that mods add.
const SCRIPT_HEADER: u16 = 23;
/// Lua instructions a script may run without asking the engine for anything.
const RUNAWAY: u32 = 20_000_000;
const HOOK: u32 = 4;

// Master clocks, fitted against the time of the original scripts in 42 scenes (6% mean error).
// A busy frame then takes too long about when the original does. The wrapper in
// runtime.lua costs instructions of its own, which are taken off again. Changing
// that file calls for a new fit.
const PER_INSTRUCTION: u64 = 336;
const WRAPPER: u64 = 7984;

// Services whose text argument may be a Lua string: position in the list.
// They also take the IDs of messages added by mods.
const TEXTS: [(u8, usize); 3] = [(0xc7, 5), (0x99, 0), (0xd6, 0)];
const NEW_TEXT: u16 = 0x4000;

struct Script {
    path: PathBuf,
    name: String,
    body: Function,
    arguments: usize,
}
struct Task {
    arguments: Vec<u16>,
    id: u16,
    thread: Thread,
}
pub struct Scripts {
    pub(super) lua: Lua,
    scripts: HashMap<u16, Script>,
    tasks: [Option<Task>; TASKS],
    steps: Rc<Cell<u32>>,
    /// Services that only read the state, by ID.
    pure: HashSet<u8>,
    /// Drawn in place of the next compressed text.
    pub text: Option<Vec<u8>>,
    /// Messages added by mods, by number, and changed texts, by the original's ID.
    added: HashMap<u16, Vec<u8>>,
    changed: HashMap<u16, Vec<u8>>,
    /// Conversations added by mods: the script that replies, and the original
    /// conversation that lends its portrait and music.
    conversations: HashMap<u16, u16>,
    pub(crate) effects: super::effects::Effects,
    pub(crate) scene_music: HashMap<u16, PathBuf>,
}

/// A variable of the engine that scripts can use as game.<name>.
#[derive(Clone, Copy)]
pub(crate) enum Variable {
    Word(Field),
    Low(Field),
    High(Field),
    Attribute(Attribute),
    Weapon,
}
impl Variable {
    /// The variables declared in variables.lua.
    fn named(name: &str) -> Option<Self> {
        use Variable::*;
        Some(match name {
            "buttons" => Word(Field::Held(0)),
            "player" => Low(Field::Player(0)),
            "elapsed" => Word(Field::Elapsed(0)),
            "helicopter_turn" => Word(Field::HelicopterTurn(0)),
            "aiming_weapon" => Word(Field::AimingWeapon(0)),
            "aiming_spell" => Word(Field::AimingSpell(0)),
            "player_hit_ticks" => Word(Field::HitTicks(0)),
            "target" => Low(Field::Target(0)),
            "weapon_pose" => Low(Field::WeaponPose(0)),
            "party_is_away" => Word(Field::PartyAway(0)),
            "unknown_1D8B" => Low(Field::Unknown1D8B(0)),
            "unknown_1D8C" => High(Field::Unknown1D8B(0)),
            "unknown_1D8D" => Low(Field::Unknown1D8D(0)),
            "unknown_1D8E" | "unknown_1D8E_signed" => High(Field::Unknown1D8D(0)),
            "matrix_nodes_high" => Low(Field::MatrixNodes(0)),
            "matrix_nodes" => High(Field::MatrixNodes(0)),
            "menu_actor" => Low(Field::MenuActor(0)),
            "menu_member" => Word(Field::MenuMember(0)),
            "unknown_1FEC" => Word(Field::Unknown1FEC(0)),
            "last_target" => Low(Field::LastTarget(0)),
            "music_setting" => Word(Field::MusicSetting(0)),
            "leave_engine" => Word(Field::LeaveEngine(0)),
            "screen_effect" => Word(Field::ScreenEffect(0)),
            "scene" => Word(Field::Scene(0)),
            "party_last" => Low(Field::PartyLast(0)),
            "magic" => Attribute(self::Attribute::Magic),
            "charisma" => Attribute(self::Attribute::Charisma),
            "computer" => Attribute(self::Attribute::Computer),
            "leadership" => Attribute(self::Attribute::Leadership),
            "negotiation" => Attribute(self::Attribute::Negotiation),
            "powerball" => Attribute(self::Attribute::Powerball),
            "heal" => Attribute(self::Attribute::Heal),
            "invisibility" => Attribute(self::Attribute::Invisibility),
            "armor_spell" => Attribute(self::Attribute::Armor),
            "summon_spirit" => Attribute(self::Attribute::SummonSpirit),
            "freeze" => Attribute(self::Attribute::Freeze),
            "spell_script" => Word(Field::SpellScript(0)),
            "has_sunglasses" => Attribute(self::Attribute::Sunglasses),
            "has_dermal_armor" => Attribute(self::Attribute::DermalArmor),
            "has_wired_reflexes" => Attribute(self::Attribute::WiredReflexes),
            "weapon" => Weapon,
            _ => return None,
        })
    }
    pub(crate) fn read(self, g: &mut Game) -> u16 {
        match self {
            Self::Word(f) => g.get(f),
            Self::Low(f) => g.low(f) as u16,
            Self::High(f) => g.high(f) as u16,
            Self::Attribute(a) => g.attribute(a) as u16,
            Self::Weapon => PLAYER.get(g, Stat::Weapon),
        }
    }
    fn write(self, g: &mut Game, v: u16) {
        match self {
            Self::Word(f) => g.set(f, v),
            Self::Low(f) => g.set_low(f, v as u8),
            Self::High(f) => g.set_high(f, v as u8),
            Self::Attribute(a) => g.set_attribute(a, v as u8),
            Self::Weapon => PLAYER.set(g, Stat::Weapon, v),
        }
    }
}

/// What a script asks for, in the order of the constants in runtime.lua.
pub enum Request {
    Service(u8, Vec<u16>),
    Child(u16, Vec<u16>),
    Get(Variable),
    Set(Variable, u16),
    Finish(Option<u16>),
    Music(Option<PathBuf>),
}

fn word(v: &Value) -> Result<u16> {
    match v {
        Value::Integer(i) => Ok(*i as u16),
        Value::Number(n) if n.fract() == 0.0 => Ok(*n as i64 as u16),
        Value::Boolean(b) => Ok(if *b { 0xffff } else { 0 }),
        _ => Err(format!("expected a whole number, got {}", v.type_name())),
    }
}
fn plain(s: &[u8]) -> Result<Vec<u8>> {
    if s.len() > LONGEST || s.iter().any(|b| !(32..127).contains(b)) {
        return Err(format!(
            "text must be up to {LONGEST} plain ASCII characters"
        ));
    }
    Ok(s.to_vec())
}
// Mods may only name files next to the registering script.
fn music_path(script: &Path, filename: &str) -> Result<PathBuf> {
    sibling(script, filename, "music")
}
pub(super) fn sibling(script: &Path, filename: &str, kind: &str) -> Result<PathBuf> {
    let path = Path::new(filename);
    if path.file_name() != Some(path.as_os_str()) || filename.contains(['/', '\\', ':']) {
        return Err(format!("{kind} must be a filename next to the Lua script"));
    }
    let file = script.with_file_name(filename);
    if file.is_symlink() || !file.is_file() {
        return Err(format!(
            "{}: expected a regular {kind} file",
            file.display()
        ));
    }
    Ok(file)
}

fn id_of(stem: &str) -> Option<u16> {
    let (_, id) = stem.rsplit_once('_')?;
    (3..=4)
        .contains(&id.len())
        .then(|| u16::from_str_radix(id, 16).ok())?
}
fn lua_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| Some(e.ok()?.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            lua_files(&path, out)?
        } else if path.extension().is_some_and(|e| e == "lua") {
            out.push(path)
        }
    }
    Ok(())
}

/// Only top-level scripts can register music and effects. Resolve each filename
/// relative to the script that registered it.
fn run_plain(
    sheet: impl Fn(u16) -> Result<super::effects::Picture>,
    lua: &Lua,
    path: &Path,
    chunk: mlua::Chunk,
    scene_music: &mut HashMap<u16, PathBuf>,
    effects: &mut super::effects::Effects,
) -> Result {
    let globals = lua.globals();
    let effects = std::cell::RefCell::new(effects);
    lua.scope(|scope| {
        let register = scope.create_function_mut(|_, (scene, file): (u16, String)| {
            let file = music_path(path, &file).map_err(mlua::Error::runtime)?;
            // Validate before committing a reload, without retaining open files.
            crate::devices::music::Player::open(&file).map_err(mlua::Error::runtime)?;
            scene_music.insert(scene, file);
            Ok(())
        })?;
        globals.raw_set("register_scene_music", register)?;
        for (name, by_map) in [
            ("register_scene_effect", false),
            ("register_map_effect", true),
        ] {
            let (registry, sheet) = (&effects, &sheet);
            let effect = scope.create_function(move |_, (id, options): (u16, Table)| {
                registry
                    .try_borrow_mut()
                    .map_err(mlua::Error::external)?
                    .register(path, id, by_map, options, sheet)
            })?;
            globals.raw_set(name, effect)?;
        }
        chunk.exec()?;
        globals.raw_set("register_scene_effect", Value::Nil)?;
        globals.raw_set("register_map_effect", Value::Nil)?;
        globals.raw_set("register_scene_music", Value::Nil)
    })
    .map_err(|e| e.to_string())
}

impl Scripts {
    /// Load dir/api, then every script below dir. Files in mods replace scripts
    /// with the same ID. Those without an ID are run once, for shared functions.
    pub fn load(rom: Assets, dir: &Path, mods: Option<&Path>) -> Result<Self> {
        let libraries = StdLib::COROUTINE | StdLib::TABLE | StdLib::STRING | StdLib::MATH;
        let lua = Lua::new_with(libraries, LuaOptions::default()).map_err(|e| e.to_string())?;
        let chunk = |path: &Path| -> Result<mlua::Chunk> {
            let source = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(lua.load(source).set_name(format!("@{}", path.display())))
        };
        let run = |path: &Path| chunk(path)?.eval::<Value>().map_err(|e| e.to_string());
        for (name, source) in [("@runtime.lua", RUNTIME), ("@variables.lua", VARIABLES)] {
            (lua.load(source).set_name(name).exec()).map_err(|e| e.to_string())?
        }
        for name in ["constants", "flags", "services", "objects", "scenes"] {
            run(&dir.join("api").join(format!("{name}.lua")))?;
        }
        let mut catalogues = vec![];
        lua_files(&dir.join("text"), &mut catalogues)?;
        for path in &catalogues {
            run(path)?;
        }
        let mut files = vec![];
        lua_files(dir, &mut files)?;
        files.retain(|p| !p.starts_with(dir.join("api")) && !p.starts_with(dir.join("text")));
        if let Some(mods) = mods {
            lua_files(mods, &mut files)?
        }
        let mut found = vec![];
        let mut plain = vec![];
        let globals = lua.globals();
        let names: Table = globals.get("SCRIPT").map_err(|e| e.to_string())?;
        let call: Function = globals.get("script_call").map_err(|e| e.to_string())?;
        for path in files {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let Some(id) = id_of(&stem) else {
                plain.push(path);
                continue;
            };
            if id >= 0x8000 {
                return Err(format!("{}: script IDs end at 7FFF", path.display()));
            }
            // Every name works as a function and as a constant.
            let bind = || -> mlua::Result<()> {
                names.raw_set(stem.as_str(), id)?;
                globals.raw_set(stem.as_str(), call.call::<Function>(id)?)
            };
            bind().map_err(|e| e.to_string())?;
            found.push((id, stem, path));
        }
        lua.load("seal()").exec().map_err(|e| e.to_string())?;
        let mut scene_music = HashMap::new();
        let mut effects = super::effects::Effects::default();
        for path in plain {
            let sheet = |kind| crate::assets::sprites::sheet(rom, kind);
            run_plain(
                sheet,
                &lua,
                &path,
                chunk(&path)?,
                &mut scene_music,
                &mut effects,
            )?;
        }
        let mut scripts = HashMap::new();
        for (id, name, path) in found {
            let Value::Function(body) = run(&path)? else {
                return Err(format!("{}: must return a function", path.display()));
            };
            let arguments = body.info().num_params as usize;
            if arguments > MAX_ARGUMENTS {
                return Err(format!("{}: too many arguments", path.display()));
            }
            scripts.insert(
                id,
                Script {
                    path,
                    name,
                    body,
                    arguments,
                },
            );
        }
        lua.load("settle()").exec().map_err(|e| e.to_string())?;
        for id in 0..ORIGINAL_SCRIPTS {
            if !scripts.contains_key(&id) {
                return Err(format!("missing Lua behavior {id:03X}"));
            }
        }
        let services: HashMap<u8, Table> =
            lua.globals().get("services").map_err(|e| e.to_string())?;
        let pure = services
            .into_iter()
            .filter(|(_, service)| service.get("pure").unwrap_or(false))
            .map(|(id, _)| id)
            .collect();
        let (added, changed) = texts(rom, &lua)?;
        let conversations: HashMap<u16, u16> = lua
            .globals()
            .get("conversation_portraits")
            .map_err(|e| e.to_string())?;
        for (id, &portrait) in &conversations {
            let arguments = scripts.get(id).map(|s| s.arguments);
            if *id < ORIGINAL_SCRIPTS || portrait > LAST_CONVERSATION || arguments != Some(2) {
                return Err(format!(
                    "Conversation {id:04X} needs a new script with two parameters and an original conversation"
                ));
            }
        }
        Ok(Self {
            lua,
            scripts,
            added,
            changed,
            conversations,
            scene_music,
            effects,
            tasks: [const { None }; TASKS],
            steps: Rc::default(),
            pure,
            text: None,
        })
    }
    /// What to draw for a compressed text: a script's own string or a changed text.
    pub fn replacement(&mut self, id: u16) -> Option<Vec<u8>> {
        self.text.take().or_else(|| self.changed.get(&id).cloned())
    }
    pub(crate) fn names(&self) -> impl Iterator<Item = (u16, &str)> {
        self.scripts
            .iter()
            .map(|(&id, script)| (id, script.name.as_str()))
    }
    /// The original conversation that lends its portrait and music to one of a mod.
    pub fn conversation_portrait(&self, id: u16) -> Option<u16> {
        self.conversations.get(&id).copied()
    }
    pub fn len(&self) -> usize {
        self.scripts.len()
    }
    /// Argument words of a script the original does not have.
    pub fn arguments(&self, id: u16) -> Option<usize> {
        self.scripts.get(&id).map(|s| s.arguments)
    }
    pub fn start(&mut self, slot: u16, id: u16, arguments: Vec<u16>) -> Result {
        let script = self
            .scripts
            .get(&id)
            .ok_or_else(|| format!("missing Lua script {id:03X}"))?;
        self.tasks[slot as usize / 2] = Some(Task {
            id,
            arguments,
            thread: self.thread(script)?,
        });
        Ok(())
    }
    pub fn stop(&mut self, slot: u16) {
        self.tasks[slot as usize / 2] = None
    }

    fn thread(&self, script: &Script) -> Result<Thread> {
        let steps = self.steps.clone();
        let make = || -> mlua::Result<Thread> {
            let thread = self.lua.create_thread(script.body.clone())?;
            thread.set_hook(
                HookTriggers::new().every_nth_instruction(HOOK),
                move |_, _| {
                    steps.set(steps.get() + HOOK);
                    if steps.get() > RUNAWAY {
                        return Err(mlua::Error::runtime("the script never waits"));
                    }
                    Ok(mlua::VmState::Continue)
                },
            )?;
            Ok(thread)
        };
        make().map_err(|e| e.to_string())
    }
    /// Whether a service only reads the state, as scripts/api/services.lua says.
    pub(crate) fn only_reads(&self, service: u8) -> bool {
        self.pure.contains(&service)
    }
    /// A script without a task, to see what it would do.
    pub(crate) fn trial(&self, id: u16) -> Result<(u16, Thread)> {
        let script = self
            .scripts
            .get(&id)
            .ok_or_else(|| format!("missing Lua script {id:03X}"))?;
        Ok((id, self.thread(script)?))
    }
    pub(crate) fn try_step(&mut self, call: &(u16, Thread), input: &[u16]) -> Result<Request> {
        let result = self.step(call.0, &call.1, input);
        self.text = None;
        Ok(result?.0)
    }
    /// Run until the next request. Also returns the Lua instructions spent.
    pub fn resume(&mut self, slot: u16, input: &[u16]) -> Result<(Request, u32)> {
        let task = self.tasks[slot as usize / 2]
            .as_ref()
            .ok_or("no script in this task")?;
        let (id, thread) = (task.id, task.thread.clone());
        self.step(id, &thread, input)
    }
    fn step(&mut self, id: u16, thread: &Thread, input: &[u16]) -> Result<(Request, u32)> {
        let name = &self.scripts[&id].name;
        self.steps.set(0);
        let mut input: MultiValue = input.iter().map(|&v| Value::Integer(v as i64)).collect();
        let request = loop {
            let output: MultiValue = thread.resume(input).map_err(|e| format!("{name}: {e}"))?;
            if thread.status() != mlua::ThreadStatus::Resumable {
                let value = optional(output.front()).map_err(|e| format!("{name}: result: {e}"))?;
                break Request::Finish(value);
            }
            match request(
                output.into_iter().collect(),
                &mut self.text,
                &self.added,
                &self.scripts[&id].path,
            ) {
                Ok(request) => break request,
                // The runtime raises it where the script made the request.
                Err(problem) => {
                    let problem = self.lua.create_string(problem).map_err(|e| e.to_string())?;
                    input = MultiValue::from_vec(vec![Value::Nil, Value::String(problem)])
                }
            }
        };
        Ok((request, self.steps.get()))
    }
}
fn optional(v: Option<&Value>) -> Result<Option<u16>> {
    match v {
        None | Some(Value::Nil) => Ok(None),
        Some(v) => word(v).map(Some),
    }
}
type TextMap = HashMap<u16, Vec<u8>>;
/// Strings from scripts/text and mods that are not in the original as they stand.
fn texts(rom: Assets, lua: &Lua) -> Result<(TextMap, TextMap)> {
    let (mut added, mut changed) = (HashMap::new(), HashMap::new());
    let mut read = || -> mlua::Result<()> {
        for entry in lua
            .globals()
            .get::<Table>("texts")?
            .sequence_values::<Table>()
        {
            let entry = entry?;
            let kind: String = entry.get("kind")?;
            let i: u16 = entry.get("id")?;
            let s: mlua::String = entry.get("text")?;
            let s = plain(&s.as_bytes())
                .map_err(|e| mlua::Error::runtime(format!("{kind} {i:#X}: {e}")))?;
            let id = match kind.as_str() {
                "text" if i >= NEW_TEXT => {
                    added.insert(i, s);
                    continue;
                }
                "text" => text::id(rom, text::MESSAGES, i),
                // Older extractions included two entries past the keyword table.
                "keyword" if matches!(i, 0x40 | 0x41) => continue,
                "keyword" => text::id(rom, text::KEYWORDS, i),
                "type" => text::id(rom, text::TYPES, i),
                "member" => text::id(rom, text::MEMBERS, i),
                _ => Some(i),
            };
            let id = id.ok_or_else(|| {
                mlua::Error::runtime(format!("the original has no {kind} {i:#X}"))
            })?;
            // Several names can share a text. An untouched one leaves it changed.
            if text::decode(rom, id) != s {
                changed.insert(id, s);
            }
        }
        Ok(())
    };
    read().map_err(|e| e.to_string())?;
    Ok((added, changed))
}
fn request(
    mut values: Vec<Value>,
    text: &mut Option<Vec<u8>>,
    added: &HashMap<u16, Vec<u8>>,
    script: &Path,
) -> Result<Request> {
    if values.is_empty() {
        return Err("coroutine.yield is reserved for the engine".into());
    }
    let code = word(&values.remove(0))?;
    if code == 7 {
        return optional(values.first()).map(Request::Finish);
    }
    if code == 8 {
        return match values.as_slice() {
            [] => Ok(Request::Music(None)),
            [Value::String(file)] => Ok(Request::Music(Some(music_path(
                script,
                &file.to_string_lossy(),
            )?))),
            _ => Err("expected a music filename".into()),
        };
    }
    let first = values.first().ok_or("incomplete request")?;
    if let (3..=6, Value::String(name)) = (code, first) {
        let name = name.to_string_lossy();
        let variable = Variable::named(&name).ok_or_else(|| format!("unknown variable {name}"))?;
        return Ok(if code <= 4 {
            Request::Get(variable)
        } else {
            Request::Set(
                variable,
                word(values.get(1).ok_or("missing value for write")?)?,
            )
        });
    }
    let target = word(first)?;
    values.remove(0);
    if code == 1
        && let Some((_, i)) = TEXTS.iter().find(|(id, _)| *id as u16 == target)
        && let Some(v) = values.get(*i)
    {
        let own = match v {
            Value::String(s) => Some(plain(&s.as_bytes())?),
            v => word(v).ok().and_then(|id| added.get(&id).cloned()),
        };
        if own.is_some() {
            *text = own;
            values[*i] = Value::Integer(0)
        }
    }
    let mut args = vec![];
    for (i, v) in values.iter().enumerate() {
        args.push(word(v).map_err(|e| format!("argument {}: {e}", i + 1))?)
    }
    Ok(match code {
        1 => Request::Service(target as u8, args),
        2 => Request::Child(target, args),
        _ => return Err(format!("unknown script request {code}")),
    })
}

impl Game<'_> {
    /// Argument bytes a new task finds.
    pub(crate) fn argument_bytes(&self, id: u16) -> Result<u16> {
        if id < ORIGINAL_SCRIPTS {
            return Ok(self.rom.0.scripts[id as usize].arguments);
        }
        self.scripts
            .as_ref()
            .and_then(|s| s.arguments(id))
            .map(|n| n as u16 * 2)
            .ok_or_else(|| format!("invalid script id {id:04X}"))
    }
    /// The memory a script took in the original. See script_memory.rs.
    pub(crate) fn script_size(&self, id: u16, arguments: u16) -> u16 {
        let known = self.rom.0.scripts.get(id as usize);
        known.map_or(SCRIPT_HEADER + arguments, |s| s.memory)
    }
    /// Run a task until it waits, starts a child or ends.
    pub(crate) fn lua_script(&mut self, task: u16, continuation: u16) -> Result {
        let mut input = if continuation == 0 {
            let task = self.lua()?.tasks[task as usize / 2]
                .as_mut()
                .ok_or("missing coroutine")?;
            let arguments = std::mem::take(&mut task.arguments);
            let time = ScriptMemory::enter(arguments.len() as u64);
            self.devices.elapse(time);
            arguments
        } else {
            vec![self.get(Field::Argument(0))]
        };
        loop {
            let (request, steps) = self.lua()?.resume(task, &input)?;
            let mut time = steps as u64 * PER_INSTRUCTION;
            if matches!(request, Request::Service(..)) {
                time = time.saturating_sub(WRAPPER)
            }
            self.spend(time)?;
            input.clear();
            match request {
                Request::Service(id, args) => {
                    self.pass(&args)?;
                    if self.service(task, id)? == ServiceFlow::Sleep {
                        return Ok(());
                    }
                    self.lua()?.text = None;
                    input.push(self.get(Field::Argument(0)));
                }
                Request::Child(id, args) => {
                    let expected = self.argument_bytes(id)? as usize / 2;
                    if args.len() > expected {
                        return Err(format!("script {id:03X} takes {expected} arguments"));
                    }
                    self.pass(&args)?;
                    self.spawn_script(id, Some(task))?;
                    return Ok(());
                }
                Request::Get(field) => input.push(field.read(self)),
                Request::Set(field, v) => field.write(self, v),
                Request::Music(file) => {
                    if let Some(path) = file {
                        if self.get(Field::MusicSetting(0)) & 2 != 0 {
                            let track = self.get(Field::ActiveTrack(0));
                            self.play_file(&path, track)?;
                        }
                    } else {
                        self.devices.music.player = None;
                        self.play_music(0)?;
                    }
                }
                Request::Finish(value) => {
                    self.lua()?.stop(task);
                    if let Some(v) = value {
                        self.set(Field::Argument(0), v)
                    }
                    return Ok(());
                }
            }
        }
    }
    fn lua(&mut self) -> Result<&mut Scripts> {
        self.scripts
            .as_mut()
            .ok_or_else(|| "Lua is not loaded".into())
    }
    fn pass(&mut self, args: &[u16]) -> Result {
        if args.len() > MAX_ARGUMENTS {
            return Err("too many arguments".into());
        }
        for (i, &v) in args.iter().enumerate() {
            self.set(Field::Argument(i as u32 * 2), v)
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn lua_replaces_scene_music_without_game_assets() {
        let lua = Lua::new();
        let script = Path::new("tests/fixtures/music.lua");
        let mut tracks = HashMap::from([(3, PathBuf::from("previous.spc"))]);
        let chunk = lua.load(
            r#"
            assert(not pcall(register_scene_music, 3, "../jazz.spc"))
            register_scene_music(3, "jazz.spc")
            assert(not pcall(register_scene_music, 3, "missing.spc"))
        "#,
        );
        run_plain(
            |_| Err(String::new()),
            &lua,
            script,
            chunk,
            &mut tracks,
            &mut Default::default(),
        )
        .unwrap();
        assert_eq!(tracks[&3], Path::new("tests/fixtures/jazz.spc"));
        assert!(
            lua.globals()
                .get::<Value>("register_scene_music")
                .unwrap()
                .is_nil()
        );
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn lua_music_uses_the_behavior_directory() {
        let dir = std::env::temp_dir().join(format!("shadowjog-{}-music", std::process::id()));
        let nested = dir.join("room");
        fs::create_dir_all(&nested).unwrap();
        fs::copy("tests/fixtures/jazz.spc", nested.join("test.spc")).unwrap();
        fs::write(
            nested.join("music_1000.lua"),
            r#"
            return function()
                assert(not pcall(play_music, "../test.spc"))
                play_music("test.spc")
                sleep(1)
                stop_music()
            end
        "#,
        )
        .unwrap();
        let mut g = crate::play::controls::tests::club();
        g.mods = Some(dir.clone());
        g.clear_tasks();
        g.scripts = Some(g.load_scripts().unwrap());
        g.set(Field::MusicSetting(0), 3);
        let task = g.spawn_script(0x1000, None).unwrap();
        g.set(Field::Current(0), task);
        g.tasks().unwrap();
        assert!(g.devices.music.playing);
        g.tasks().unwrap();
        assert!(!g.devices.music.playing);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn mods_replace_scripts_and_texts() {
        let rom = crate::test_assets();
        let load = |name: &str, files: &[(&str, &str)]| {
            let dir = std::env::temp_dir().join(format!("shadowjog-{}-{name}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            for (name, body) in files {
                fs::write(dir.join(name), body).unwrap()
            }
            let result = Scripts::load(rom, "assets/scripts".as_ref(), Some(&dir));
            fs::remove_dir_all(&dir).unwrap();
            result
        };
        // The values stay across a yield to the scheduler.
        let mut g = crate::test_game(usize::MAX);
        g.scripts = Some(
            load(
                "variables",
                &[(
                    "count_126.lua",
                    r#"
        local visits = 0
        return function(actor)
            game.scene = 0x1234
            visits = visits + 0x5634
            game.weapon = 0x08ce
            game.magic = 7
            game.aiming_weapon = 0x1234
            sleep(1)
            assert(game.weapon == 0x08ce and game.magic == 7)
            assert(game.aiming_weapon == 0x1234)
            game.scene = visits
        end"#,
                )],
            )
            .unwrap(),
        );
        g.clear_tasks();
        let task = g.spawn_script(0x126, None).unwrap();
        g.set(Field::Current(0), task);
        g.tasks().unwrap();
        assert_eq!(g.get(Field::Scene(0)), 0x1234);
        g.tasks().unwrap();
        assert_eq!(g.get(Field::Scene(0)), 0x5634);
        let mut scripts = load(
            "good",
            &[
                (
                    "texts.lua",
                    "TEXT.not_enough_money = 'Broke!' TEXT.mine = 'New line'
                 KEYWORD.akimi = 'Akimi T.' SPEECH.hmmm_unknown = 'Woof!'",
                ),
                (
                    "matchbox_126.lua",
                    "return function(self)
                   message(1, 1, 9, 3, 0, TEXT.mine, 1)
                   message(1, 1, 9, 3, 0, TEXT.not_enough_money, 1)
                   message(1, 1, 9, 3, 0, 'Direct', 1)
                   firework_1000(self, 7)
                   spawn(TYPE.unheard_of, 0, 0, 0, SCRIPT.firework_1000)
                 end",
                ),
                (
                    "firework_1000.lua",
                    "return function(self, size) sleep(size) end",
                ),
            ],
        )
        .unwrap();
        for (table, i, s) in [
            (crate::assets::text::MESSAGES, 2, "Broke!"),
            (crate::assets::text::KEYWORDS, 0, "Akimi T."),
        ] {
            let id = crate::assets::text::id(rom, table, i).unwrap();
            assert_eq!(scripts.replacement(id).unwrap(), s.as_bytes());
        }
        // Nothing else counts as changed.
        assert_eq!(scripts.changed.len(), 3);
        assert_eq!(scripts.arguments(0x1000), Some(2));
        scripts.start(0, 0x126, vec![2]).unwrap();
        let mut texts = vec![];
        for input in [&[2][..], &[], &[]] {
            let (Request::Service(0xc7, args), _) = scripts.resume(0, input).unwrap() else {
                panic!("expected a message")
            };
            texts.push((args[5], scripts.text.take()));
        }
        assert_eq!(texts[0], (0, Some(b"New line".to_vec())));
        assert_eq!(texts[1], (2, None));
        assert_eq!(texts[2], (0, Some(b"Direct".to_vec())));
        let (Request::Child(0x1000, args), _) = scripts.resume(0, &[]).unwrap() else {
            panic!("expected a call")
        };
        assert_eq!(args, [2, 7]);
        // Errors name the file and the line.
        let error = scripts.resume(0, &[0]).err().unwrap();
        assert!(error.contains("matchbox_126.lua:6:"), "{error}");
        assert!(error.contains("unknown name TYPE.unheard_of"), "{error}");

        let error = load("typo", &[("t.lua", "SPEECH.nobody = 'x'")])
            .err()
            .unwrap();
        assert!(error.contains("t.lua:1:"), "{error}");
        let error = load("long", &[("t.lua", "TEXT.mine = ('x'):rep(256)")])
            .err()
            .unwrap();
        assert!(error.contains("255"), "{error}");
        let mut scripts = load(
            "count",
            &[(
                "a_126.lua",
                "return function(self)\n  sleep(1)\n  remove()\nend",
            )],
        )
        .unwrap();
        scripts.start(0, 0x126, vec![2]).unwrap();
        scripts.resume(0, &[2]).unwrap();
        let error = scripts.resume(0, &[1]).err().unwrap();
        assert!(
            error.contains("a_126.lua:3: expected 1 arguments"),
            "{error}"
        );
    }
}
