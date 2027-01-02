//! Shadowrun, for modern computers. See README.md for how the parts fit together.
#![cfg_attr(
    all(windows, not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

mod assets;
mod devices;
mod editor;
mod extract;
mod host;
mod interface;
mod play;
mod render;
mod scene;
mod scripts;
mod state;
mod story;

use crate::assets::Asset;
use assets::Assets;
use devices::Devices;
use devices::settings::{DARK, Setting::*};
use host::Host;
use std::{env, fs};
use story::title::Choice;

use devices::video::*;
/// Raised when L, R, Start and Select are held together.
const SOFT_RESET: &str = "soft reset";
/// Where the port's settings are kept.
const SETTINGS: &str = "shadowjog.cfg";
type Result<T = ()> = std::result::Result<T, String>;

struct Game<'a> {
    rom: Assets<'a>,
    devices: Devices,
    host: Host,
    token: u8,
    bank: assets::Place,
    /// The sound driver is called from the engine, with interrupts running.
    in_engine: bool,
    /// Text is being drawn while the clock stands still.
    instant: bool,
    /// How far the cursor is beside the original's screen, in 1/256 pixels.
    aside: i32,
    /// Sprites beside the screen, and the place in the list they go before.
    beside: Vec<(u32, devices::picture::Sprite)>,
    scripts: Option<scripts::lua::Scripts>,
    script_memory: scripts::memory::ScriptMemory,
    /// The mod folder that was asked for.
    mods: Option<std::path::PathBuf>,
    levels: Option<std::path::PathBuf>,
    patches: std::path::PathBuf,
    map_id: u16,
    active_map: Option<assets::patches::Document>,
    world: assets::world::Runtime,
    debug: host::debug::Debug,
    heard: interface::topics::Heard,
    /// Text is being drawn in bold.
    bold: bool,
    quick: Option<play::quick::Quick>,
}
impl<'a> Game<'a> {
    fn new(bytes: &'a std::sync::Arc<assets::Catalog>, devices: Devices, mut host: Host) -> Self {
        host.font = Some(render::overlay::Font::new(Assets(bytes)));
        Self {
            rom: Assets(bytes),
            devices,
            host,
            token: 0,
            bank: assets::Place::linked(0, 0),
            in_engine: false,
            instant: false,
            aside: 0,
            beside: vec![],
            scripts: None,
            script_memory: Default::default(),
            mods: None,
            levels: None,
            patches: "patches".into(),
            map_id: 0,
            active_map: None,
            world: Default::default(),
            debug: Default::default(),
            heard: Default::default(),
            bold: false,
            quick: None,
        }
    }
}
impl Game<'_> {
    fn mark(&self, s: &str) {
        println!("{:5} {s}", self.host.time())
    }
    // Keep ticking video and audio during SPC handshakes and frame waits.
    fn clock(&mut self, cycles: u64) -> Result {
        let hw = &mut self.devices;
        let start = hw.frame_number();
        hw.elapse(cycles);
        hw.tick();
        hw.tick_events();
        if hw.frame_number() != start {
            self.host.present(hw)?
        }
        Ok(())
    }
    fn spend(&mut self, mut cycles: u64) -> Result {
        while cycles > 256 {
            self.clock(256)?;
            cycles -= 256
        }
        self.clock(cycles)
    }
    fn frame(&mut self) -> Result {
        let start = self.host.frame;
        while start == self.host.frame {
            self.clock(256)?
        }
        Ok(())
    }
    fn until(&mut self, end: usize) -> Result {
        while self.host.frame < end {
            self.frame()?
        }
        Ok(())
    }
    fn fade(&mut self, inward: bool) -> Result {
        for b in 0..16 {
            set(
                &mut self.devices,
                Brightness,
                if inward { b } else { 15 - b },
            );
            self.frame()?
        }
        if !inward {
            set(&mut self.devices, Brightness, DARK)
        }
        Ok(())
    }
    fn prepare(&mut self, list: Asset) {
        reset(&mut self.devices);
        scene(&mut self.devices, self.rom, list)
    }
    // Preparing a stage takes no time here. The frames to wait for are those
    // on which the original had finished it.
    fn cards(&mut self) -> Result {
        self.host.sides(render::renderer::Sides::Card);
        self.mark("Copyright");
        let start = self.host.frame;
        self.prepare(Asset::LicenseStage);
        self.until(start + 8)?;
        self.fade(true)?;
        self.boot_spc()?;
        self.until(start + 178)?;
        self.fade(false)?;
        self.restore_settings()?;
        self.mark("Publisher logos");
        self.prepare(Asset::PublisherStage);
        self.until(start + 205)?;
        self.fade(true)?;
        self.until(start + 401)?;
        self.fade(false)?;
        self.host.sides(render::renderer::Sides::Black);
        self.apply_sound()
    }
    fn run(&mut self) -> Result {
        loop {
            match self.power_on() {
                Err(e) if e == SOFT_RESET => self.reboot()?,
                result => return result,
            }
        }
    }
    /// Start again from the beginning. Only the saved games stay.
    fn reboot(&mut self) -> Result {
        self.mark("Soft reset");
        let rom = std::sync::Arc::clone(self.rom.0);
        let save = self.devices.backup();
        self.devices = Devices::new(rom, Some(&save));
        (self.token, self.bank, self.in_engine) = (0, assets::Place::linked(0, 0), false);
        (self.instant, self.debug.open, self.bold) = (false, false, false);
        self.beside.clear();
        self.host.title_menu = false;
        self.host.game_menu = false;
        self.host.powered = self.host.frame;
        Ok(())
    }
    fn power_on(&mut self) -> Result {
        let start = self.host.frame;
        self.devices.enable_fast_assets();
        self.devices.frame_events(false, true);
        self.cards()?;
        self.set_low(state::Field::MusicSetting(0), 3);
        self.sound_bank(3)?;
        self.until(start + 475)?;
        let mut short = self.movie()?;
        let mut after_demo = false;
        loop {
            match self.title(short)? {
                Choice::Demo if after_demo => {
                    self.movie()?;
                    after_demo = false
                }
                choice => {
                    self.engine(choice)?;
                    self.sound_bank(3)?;
                    self.movie_sound()?;
                    after_demo = choice == Choice::Demo;
                    if !after_demo {
                        self.request(1, 0)?
                    }
                }
            }
            short = false;
        }
    }
}

fn main() {
    // AppKit owns the main thread, including the first-run file picker.
    #[cfg(target_os = "macos")]
    let result = start();
    #[cfg(not(target_os = "macos"))]
    let result = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(start)
        .unwrap()
        .join()
        .unwrap();
    if let Err(e) = result {
        eprintln!("{e}");
        #[cfg(all(windows, not(debug_assertions), not(test)))]
        if !env::args_os().any(|arg| arg == "--headless" || arg == "--prepare") {
            show_error(&e);
        }
        std::process::exit(1)
    }
}

#[cfg(all(windows, not(debug_assertions), not(test)))]
fn show_error(message: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(owner: usize, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    let text: Vec<_> = message.encode_utf16().chain([0]).collect();
    let title: Vec<_> = "Shadowjog Modern".encode_utf16().chain([0]).collect();
    // SAFETY: Both strings are null-terminated and live through the call.
    unsafe { MessageBoxW(0, text.as_ptr(), title.as_ptr(), 0x10) };
}

fn start() -> Result {
    // All default paths, including those used by the editors, are relative.
    if let Some(dir) = env::var_os("RECOMPLAUNCHER_DATA").filter(|d| !d.is_empty()) {
        env::set_current_dir(&dir).map_err(|e| format!("Cannot open {dir:?}: {e}"))?;
    }
    let args: Vec<_> = env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| args.iter().find_map(|s| s.strip_prefix(name));
    let frames = value("--frames=")
        .map(|v| v.parse::<usize>().map_err(|e| e.to_string()))
        .transpose()?;
    let headless = flag("--headless");
    let assets = std::path::Path::new(value("--assets=").unwrap_or("assets"));
    if flag("--prepare") {
        return extract::prepare(value("--game=").map(std::path::Path::new), assets);
    }
    if let Some(rom) = value("--extract=") {
        return extract::run(rom.as_ref(), assets);
    }
    if !headless && assets::needs_setup(assets) && !extract::select(assets)? {
        return Ok(());
    }
    let bytes = std::sync::Arc::new(assets::Catalog::load(assets)?);
    let mut host = Host::new(
        headless,
        flag("--mute"),
        frames.unwrap_or(if headless { 4000 } else { usize::MAX }),
    )?;
    // Only play in a window remembers settings, so that replays do not differ.
    let kept = match headless {
        true => String::new(),
        false => fs::read_to_string(SETTINGS).unwrap_or_default(),
    };
    let (mut settings, effect) = host::Settings::from_text(&kept);
    settings.wide |= flag("--wide");
    settings.instant_text |= flag("--instant-text");
    settings.new_topics |= flag("--new-topics");
    settings.quick_items |= flag("--quick-items");
    if flag("--bug-fixes") {
        settings.fixes.fill(true)
    }
    // A shader or a wide picture needs the graphics card, also without a window.
    let shader = value("--shader=");
    if !flag("--software") && (!headless || shader.is_some() || settings.wide) {
        let name = shader.or(effect.as_deref()).unwrap_or("sharp");
        host.use_card(name).or_else(|e| match shader {
            Some(_) => Err(e),
            // The file of a remembered one may be gone.
            None => {
                eprintln!("{e}");
                host.use_card("sharp")
            }
        })?
    }
    if let Some(list) = value("--sprites=") {
        for entry in list.split(',') {
            let (rank, shader) = entry.split_once(':').ok_or("expected sprite:shader")?;
            let i = rank.parse::<usize>().map_err(|_| "invalid sprite number")?;
            *host
                .sprite_shaders
                .get_mut(i)
                .ok_or("sprite must be 0..127")? = match shader {
                "flash" => 1,
                "mono" => 2,
                "normal" => 0,
                _ => return Err(format!("unknown sprite shader {shader}")),
            }
        }
    }
    host.set(settings)?;
    if !headless {
        host.keep_settings(SETTINGS)
    }
    if let Some(items) = value("--capture=") {
        for s in items.split(',') {
            host.capture.push(s.parse().map_err(|_| "invalid frame")?)
        }
    }
    if let Some(items) = value("--input=") {
        for pair in items.split(',') {
            let (f, button) = pair.split_once(':').ok_or("expected frame:button")?;
            let named = |name: &str| name.eq_ignore_ascii_case(button);
            let menu = host::MENUS.iter().find(|m| named(m.1));
            let bit = if let Some((_, _, bit)) = menu {
                *bit
            } else {
                let i = host::KEYS.iter().position(|(_, name)| named(name));
                0x8000 >> i.ok_or("unknown button")?
            };
            host.events
                .push((f.parse().map_err(|_| "invalid input frame")?, bit));
        }
    }
    let level_dir = Some(assets.join("levels"));
    assets::levels::unpack(Assets(&bytes), level_dir.as_ref().unwrap())?;
    let save = value("--save=").or(if headless {
        None
    } else {
        Some("shadowjog.srm")
    });
    let sram = match save {
        Some(path) if std::path::Path::new(path).exists() => {
            let data = fs::read(path).map_err(|e| e.to_string())?;
            if data.len() != state::save::SIZE {
                return Err("A save file must have 8192 bytes".into());
            }
            Some(data)
        }
        _ => None,
    };
    let devices = Devices::new(std::sync::Arc::clone(&bytes), sram.as_deref());
    let mut game = Game::new(&bytes, devices, host);
    game.levels = level_dir;
    game.patches = value("--patches=").unwrap_or("patches").into();
    game.mods = value("--mods=").map(Into::into);
    let scripts = game.load_scripts()?;
    println!("{} Lua scripts", scripts.len());
    game.scripts = Some(scripts);
    // Report an engine error only after the save file has been written.
    let outcome = game
        .run()
        .or_else(|e| if e.is_empty() { Ok(()) } else { Err(e) });
    let h = &game.host;
    println!(
        "{} frames, {} visible, {} nonzero stereo pairs, peak {}",
        h.frame, h.visible, h.audible, h.peak
    );
    if let Some(path) = save {
        let data = game.devices.backup();
        fs::write(path, data).map_err(|e| e.to_string())?
    }
    outcome
}

#[cfg(test)]
fn test_assets() -> Assets<'static> {
    static ASSETS: std::sync::LazyLock<std::sync::Arc<assets::Catalog>> =
        std::sync::LazyLock::new(|| {
            assets::Catalog::load("assets".as_ref())
                .expect("run with --extract=ROM")
                .into()
        });
    Assets(&ASSETS)
}
/// A game without a window that ends after some frames.
#[cfg(test)]
fn test_game(limit: usize) -> Game<'static> {
    let assets = test_assets();
    let devices = Devices::new(std::sync::Arc::clone(assets.0), None);
    Game::new(assets.0, devices, Host::new(true, true, limit).unwrap())
}
#[cfg(test)]
fn test_scripts() -> scripts::lua::Scripts {
    scripts::lua::Scripts::load(test_assets(), "assets/scripts".as_ref(), None).unwrap()
}
