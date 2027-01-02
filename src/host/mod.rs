//! The window: keys, mouse and controllers in, pictures and sound out, and the
//! menus of this version. Without a window it plays a list of key presses.
pub(crate) mod debug;
pub(crate) mod input;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod pads;
use crate::Result;
use crate::devices::Devices;
use crate::devices::audio::Output;
#[cfg(windows)]
use crate::devices::picture::{HEIGHT, WIDTH};
use crate::render::overlay::{self, Font, Image, Menu, Page};
use crate::render::renderer::{self, Renderer};

use minifb::Key;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::Window;
#[cfg(not(target_os = "linux"))]
pub(crate) use minifb::Window;
#[cfg(not(target_os = "linux"))]
use minifb::{Scale, ScaleMode, WindowOptions};
use std::time::{Duration, Instant};
pub const KEYS: [(Key, &str); 12] = [
    (Key::Z, "B"),
    (Key::A, "Y"),
    (Key::RightShift, "Select"),
    (Key::Enter, "Start"),
    (Key::Up, "Up"),
    (Key::Down, "Down"),
    (Key::Left, "Left"),
    (Key::Right, "Right"),
    (Key::X, "A"),
    (Key::S, "X"),
    (Key::Q, "L"),
    (Key::W, "R"),
];

const SETTINGS: u16 = 1;
const DEBUG: u16 = 2;
const SHADERS: u16 = 4;
const RELOAD: u16 = 8;
const MENU_BITS: u16 = SETTINGS | DEBUG | SHADERS | RELOAD;
/// Keys of the port's menus and for loading the scripts again, with their names in --input and bits that the
/// controller does not use.
pub const MENUS: [(Key, &str, u16); 4] = [
    (Key::F1, "Settings", SETTINGS),
    (Key::F2, "Debug", DEBUG),
    (Key::F3, "Shaders", SHADERS),
    (Key::F5, "Reload", RELOAD),
];
/// Frames for which a press of the debug or reload key waits for the game to look.
const PATIENCE: usize = 15;
const TITLE: &str = "Shadowjog  |  F1: Port Options   Alt+Enter: fullscreen   F2: debug   F3: shaders   F5: reload scripts   F8: map editor   Tab: fast   Esc: back / exit";

/// Let the window have as many pixels as it covers. Otherwise Windows stretches
/// the picture afterwards.
#[cfg(windows)]
mod density {
    use std::ffi::c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetProcessDpiAwarenessContext(context: isize) -> i32;
        fn GetDpiForWindow(window: *mut c_void) -> u32;
        fn GetWindowLongW(hwnd: *mut c_void, index: i32) -> i32;
        fn SetWindowLongW(hwnd: *mut c_void, index: i32, value: i32) -> i32;
        fn ShowWindow(hwnd: *mut c_void, how: i32) -> i32;
        fn GetWindowRect(window: *mut c_void, rect: *mut [i32; 4]) -> i32;
        fn GetClientRect(window: *mut c_void, rect: *mut [i32; 4]) -> i32;
        fn IsZoomed(window: *mut c_void) -> i32;
        fn MonitorFromWindow(window: *mut c_void, flags: u32) -> *mut c_void;
        fn GetMonitorInfoW(monitor: *mut c_void, info: *mut MonitorInfo) -> i32;
        fn SetWindowPos(
            window: *mut c_void,
            after: *mut c_void,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
    }
    /// The layout of MONITORINFO.
    #[repr(C)]
    struct MonitorInfo {
        size: u32,
        whole: [i32; 4],
        /// Without the task bar.
        work: [i32; 4],
        flags: u32,
    }
    const PER_MONITOR_V2: isize = -4;
    /// MONITOR_DEFAULTTONEAREST.
    const NEAREST: u32 = 2;
    /// SWP_NOZORDER and SWP_NOACTIVATE.
    const PLACE: u32 = 4 | 16;
    /// SWP_NOMOVE, SWP_NOZORDER and SWP_NOACTIVATE.
    const SIZE_ONLY: u32 = 2 | 4 | 16;

    /// Comes before the first window.
    pub fn declare() {
        // SAFETY: the call takes a number.
        unsafe { SetProcessDpiAwarenessContext(PER_MONITOR_V2) };
    }
    /// Make the inside this large, in units of a screen with normal density.
    pub fn fit(window: &minifb::Window, size: [i32; 2]) {
        let window = window.get_window_handle();
        let (mut outer, mut inner) = ([0; 4], [0; 4]);
        // SAFETY: the window is open, and both arrays have the layout of RECT.
        unsafe {
            let density = GetDpiForWindow(window) as i32;
            if density == 0
                || GetWindowRect(window, &mut outer) == 0
                || GetClientRect(window, &mut inner) == 0
            {
                return;
            }
            let [width, height] = [0, 1].map(|i| {
                size[i] * density / 96 + (outer[i + 2] - outer[i]) - (inner[i + 2] - inner[i])
            });
            SetWindowPos(window, std::ptr::null_mut(), 0, 0, width, height, SIZE_ONLY);
        }
    }
    /// Give the inside these proportions. It keeps its height and its middle if
    /// the screen has room. A maximized window stays as it is.
    pub fn reshape(window: &minifb::Window, shape: [i32; 2]) {
        let window = window.get_window_handle();
        let (mut outer, mut inner) = ([0; 4], [0; 4]);
        let mut monitor = MonitorInfo {
            size: size_of::<MonitorInfo>() as u32,
            whole: [0; 4],
            work: [0; 4],
            flags: 0,
        };
        // SAFETY: the window is open, both arrays have the layout of RECT, and
        // the record has the layout and size of MONITORINFO.
        unsafe {
            if IsZoomed(window) != 0
                || GetWindowRect(window, &mut outer) == 0
                || GetClientRect(window, &mut inner) == 0
                || GetMonitorInfoW(MonitorFromWindow(window, NEAREST), &mut monitor) == 0
                || inner[3] <= 0
            {
                return;
            }
            let [x, y, width, height] =
                place(outer, inner[2..].try_into().unwrap(), monitor.work, shape);
            SetWindowPos(window, std::ptr::null_mut(), x, y, width, height, PLACE);
        }
    }
    #[derive(Clone, Copy)]
    pub struct Placement {
        rect: [i32; 4],
        style: i32,
        maximized: bool,
    }
    pub fn fullscreen(
        window: &minifb::Window,
        previous: &mut Option<Placement>,
        on: bool,
    ) -> crate::Result {
        if previous.is_some() == on {
            return Ok(());
        }
        let hwnd = window.get_window_handle();
        const STYLE: i32 = -16;
        const FRAME: i32 = 0x00cf0000;
        const UPDATE: u32 = 0x20 | 4;
        // SAFETY: hwnd belongs to this thread. RECT and MONITORINFO use the
        // layouts above. Keep the same HWND so the GPU surface remains valid.
        unsafe {
            if let Some(old) = *previous {
                let [x, y, r, b] = old.rect;
                SetWindowLongW(hwnd, STYLE, old.style);
                if SetWindowPos(hwnd, std::ptr::null_mut(), x, y, r - x, b - y, UPDATE) == 0 {
                    return Err("Cannot restore window".into());
                }
                if old.maximized {
                    ShowWindow(hwnd, 3);
                }
                *previous = None;
                return Ok(());
            }
            let mut monitor = MonitorInfo {
                size: size_of::<MonitorInfo>() as u32,
                whole: [0; 4],
                work: [0; 4],
                flags: 0,
            };
            if GetMonitorInfoW(MonitorFromWindow(hwnd, NEAREST), &mut monitor) == 0 {
                return Err("Cannot find display".into());
            }
            let maximized = IsZoomed(hwnd) != 0;
            if maximized {
                ShowWindow(hwnd, 9);
            }
            let mut rect = [0; 4];
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return Err("Cannot read window bounds".into());
            }
            let style = GetWindowLongW(hwnd, STYLE);
            let [x, y, r, b] = monitor.whole;
            SetWindowLongW(hwnd, STYLE, style & !FRAME);
            if SetWindowPos(hwnd, std::ptr::null_mut(), x, y, r - x, b - y, UPDATE) == 0 {
                SetWindowLongW(hwnd, STYLE, style);
                return Err("Cannot fill display".into());
            }
            *previous = Some(Placement {
                rect,
                style,
                maximized,
            });
        }
        Ok(())
    }
    /// Position and size of the window. Rectangles are left, top, right, bottom.
    fn place(outer: [i32; 4], inner: [i32; 2], work: [i32; 4], shape: [i32; 2]) -> [i32; 4] {
        let old = [0, 1].map(|i| outer[i + 2] - outer[i]);
        let border = [0, 1].map(|i| old[i] - inner[i]);
        let room = [0, 1].map(|i| work[i + 2] - work[i] - border[i]);
        let height = inner[1].min(room[1]).min(room[0] * shape[1] / shape[0]);
        let size = [height * shape[0] / shape[1], height];
        let [x, y] = [0, 1].map(|i| {
            let size = size[i] + border[i];
            let start = outer[i] + (old[i] - size) / 2;
            start.clamp(work[i], (work[i + 2] - size).max(work[i]))
        });
        [x, y, size[0] + border[0], size[1] + border[1]]
    }
    #[test]
    fn windows_stay_on_the_screen() {
        let work = [0, 0, 1920, 1040];
        let outer = [100, 50, 100 + 1040, 50 + 935];
        // Wider around its middle.
        let wide = place(outer, [1024, 896], work, [400, 224]);
        assert_eq!(wide, [0, 50, 1616, 935]);
        // And back, now from the edge.
        let back = place([0, 50, 1616, 985], [1600, 896], work, [256, 224]);
        assert_eq!(back, [288, 50, 1040, 935]);
        // Too large for a small screen.
        let [x, y, width, height] = place(outer, [1024, 896], [0, 0, 1280, 700], [400, 224]);
        assert!(x >= 0 && y >= 0 && x + width <= 1280 && y + height <= 700);
        assert!((width - 16 - (height - 39) * 400 / 224).abs() < 2)
    }
}

const FIXES: usize = 4;
/// A mistake of the original that the player can have corrected. The README says
/// more about each.
#[derive(Clone, Copy, PartialEq)]
pub enum Fix {
    Vest,
    Firearms,
    HeadComputer,
    DefaultWeapons,
}
impl Fix {
    /// In the order of the menu, with their names there and in the settings file.
    pub const ALL: [(Self, &'static str, &'static str); FIXES] = [
        (Self::Vest, "Bulletproof Vest in stock", "fix_vest"),
        (Self::Firearms, "Firearms caps at 9", "fix_firearms"),
        (
            Self::HeadComputer,
            "Pushkin softlock fix",
            "fix_head_computer",
        ),
        (
            Self::DefaultWeapons,
            "Shadowrunner stat fix",
            "fix_default_weapons",
        ),
    ];
}

/// What the port does differently from the original, if the player wants.
#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    pub wide: bool,
    pub instant_text: bool,
    /// Topics with a reply that the player has not heard are bold, and so is
    /// Talk while there is something new to hear.
    pub new_topics: bool,
    /// The menu of an actor has the items that work on it.
    pub quick_items: bool,
    pub nightfall: bool,
    /// Which mistakes of the original are corrected, in the order of `Fix`.
    pub fixes: [bool; FIXES],
    pub fullscreen: bool,
    pub gamepad: bool,
    /// Controllers rumble when the player shoots or is hit.
    pub rumble: bool,
    /// The right stick moves the cursor, and the player walks meanwhile.
    pub stick_cursor: bool,
    /// The hand stays out while the mouse is in use.
    pub mouse_cursor: bool,
    pub bindings: input::Bindings,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            wide: false,
            instant_text: false,
            new_topics: false,
            quick_items: false,
            nightfall: false,
            fixes: Default::default(),
            fullscreen: false,
            gamepad: true,
            rumble: true,
            stick_cursor: false,
            mouse_cursor: true,
            bindings: Default::default(),
        }
    }
}
impl Settings {
    pub fn fixes(&self, fix: Fix) -> bool {
        self.fixes[fix as usize]
    }
    /// Read what to_text writes: the settings and the shader.
    pub fn from_text(text: &str) -> (Self, Option<String>) {
        let value = |name: &str| {
            text.lines()
                .filter_map(|l| l.split_once('='))
                .find(|(n, _)| n.trim() == name)
                .map(|(_, v)| v.trim().to_string())
        };
        let mut settings = Self {
            wide: value("screen").as_deref() == Some("wide"),
            instant_text: value("text").as_deref() == Some("instant"),
            new_topics: value("new_topics").as_deref() == Some("on"),
            quick_items: value("quick_items").as_deref() == Some("on"),
            nightfall: value("nightfall").as_deref() == Some("on"),
            fixes: Fix::ALL.map(|(_, _, key)| value(key).as_deref() == Some("on")),
            fullscreen: value("display").as_deref() == Some("borderless"),
            gamepad: value("gamepad").as_deref() != Some("off"),
            rumble: value("rumble").as_deref() != Some("off"),
            stick_cursor: value("stick_cursor").as_deref() == Some("on"),
            mouse_cursor: value("mouse_cursor").as_deref() != Some("click"),
            bindings: Default::default(),
        };
        settings.bindings.load(text);
        (settings, value("shader"))
    }
    fn to_text(self, shader: Option<&str>) -> String {
        let screen = if self.wide { "wide" } else { "original" };
        let text = if self.instant_text {
            "instant"
        } else {
            "original"
        };
        let mut lines = format!("screen={screen}\ntext={text}\n");
        let display = if self.fullscreen {
            "borderless"
        } else {
            "windowed"
        };
        let on = |b| if b { "on" } else { "off" };
        lines += &format!(
            "display={display}\ngamepad={}\nrumble={}\nstick_cursor={}\nnew_topics={}\nquick_items={}\n",
            on(self.gamepad),
            on(self.rumble),
            on(self.stick_cursor),
            on(self.new_topics),
            on(self.quick_items)
        );
        lines += &format!("nightfall={}\n", on(self.nightfall));
        for (fix, _, key) in Fix::ALL {
            lines += &format!("{key}={}\n", on(self.fixes(fix)))
        }
        let mouse = if self.mouse_cursor { "always" } else { "click" };
        lines += &format!("mouse_cursor={mouse}\n");
        self.bindings.write(&mut lines);
        if let Some(shader) = shader {
            lines += &format!("shader={shader}\n")
        }
        lines
    }
}
impl Page {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Settings => "Port Options",
            Self::Enhancements => "Enhancements",
            Self::BugFixes => "Bug fixes",
            Self::Keyboard => "Keyboard bindings",
            Self::Gamepad => "Gamepad bindings",
            Self::Mouse => "Mouse bindings",
            Self::Shaders => "Shaders",
            Self::Exit => "Exit game",
            Self::Report => "Scripts not reloaded",
        }
    }
}

pub struct Host {
    /// The renderer borrows the window handles and is
    /// declared first so that it is dropped first.
    renderer: Option<Renderer>,
    window: Option<Window>,
    /// Whether the window has its first size. minifb does not notice a new size
    /// before its first update, and the picture would keep the old one.
    placed: bool,
    output: Option<Output>,
    pixels: Vec<u32>,
    /// Frames that the game has made.
    pub frame: usize,
    /// Frames shown while a menu stopped the game.
    paused: usize,
    /// Frame at which the game last started from the beginning.
    pub powered: usize,
    pub held: u16,
    pub pressed: u16,
    pub limit: usize,
    pub events: Vec<(usize, u16)>,
    pub peak: u16,
    pub audible: usize,
    pub visible: usize,
    pub capture: Vec<usize>,
    /// The debug menu's text for the title.
    own_title: Option<String>,
    deadline: Instant,
    /// Keys down in the last frame, and those that the game must not see yet.
    down: u16,
    kept: u16,
    escape_held: bool,
    /// The player chose to exit.
    exit: bool,
    /// When the debug key was pressed.
    debug_pressed: Option<usize>,
    editor_pressed: Option<usize>,
    reload_pressed: Option<usize>,
    /// What went wrong, for its page.
    report: Vec<String>,
    #[cfg(test)]
    pub felt: Vec<input::Rumble>,
    pub settings: Settings,
    pub mouse: input::Mouse,
    pads: input::Pads,
    binding: Option<Vec<Key>>,
    pub title_menu: bool,
    pub game_menu: bool,
    menu_keys: input::MenuKeys,
    mouse_hidden: bool,
    #[cfg(windows)]
    placement: Option<density::Placement>,
    pub sprite_shaders: [u32; 128],
    settings_file: Option<&'static str>,
    menu: Option<Menu>,
    pub font: Option<Font>,
}
impl Host {
    pub fn new(headless: bool, mute: bool, limit: usize) -> std::result::Result<Self, String> {
        let mut window = None;
        if !headless {
            #[cfg(windows)]
            density::declare();
            #[cfg(target_os = "linux")]
            let w = Window::new(TITLE)?;
            #[cfg(not(target_os = "linux"))]
            let mut w = Window::new(
                TITLE,
                1024,
                896,
                WindowOptions {
                    resize: true,
                    scale: Scale::X1,
                    scale_mode: ScaleMode::AspectRatioStretch,
                    ..Default::default()
                },
            )
            .map_err(|e| e.to_string())?;
            #[cfg(target_os = "macos")]
            mac::prepare(&w);
            #[cfg(not(target_os = "linux"))]
            w.set_target_fps(0);
            window = Some(w)
        }
        let output = if mute || headless {
            None
        } else {
            match Output::open() {
                Ok(o) => Some(o),
                Err(e) => {
                    eprintln!("Audio unavailable: {e}");
                    None
                }
            }
        };
        Ok(Self {
            renderer: None,
            sprite_shaders: [0; 128],
            window,
            placed: false,
            output,
            pixels: vec![0; 512 * 448],
            frame: 0,
            paused: 0,
            powered: 0,
            held: 0,
            pressed: 0,
            limit,
            events: vec![],
            peak: 0,
            audible: 0,
            visible: 0,
            capture: vec![],
            own_title: None,
            deadline: Instant::now(),
            down: 0,
            kept: 0,
            escape_held: false,
            exit: false,
            debug_pressed: None,
            editor_pressed: None,
            reload_pressed: None,
            report: vec![],
            #[cfg(test)]
            felt: vec![],
            settings: Settings::default(),
            mouse: Default::default(),
            pads: Default::default(),
            binding: None,
            title_menu: false,
            game_menu: false,
            menu_keys: Default::default(),
            mouse_hidden: false,
            #[cfg(windows)]
            placement: None,
            settings_file: None,
            menu: None,
            font: None,
        })
    }
    /// Frames shown so far, also while a menu stopped the game. --input,
    /// --capture and --frames count these.
    pub fn time(&self) -> usize {
        self.frame + self.paused
    }
    /// Whether the debug key was pressed a moment ago. Says so once.
    pub fn debug_key(&mut self) -> bool {
        let pressed = self.debug_pressed.take();
        pressed.is_some_and(|frame| self.frame - frame <= PATIENCE)
    }
    pub fn edit_requested(&mut self) -> bool {
        self.editor_pressed
            .take()
            .is_some_and(|at| self.frame - at <= PATIENCE)
    }
    pub fn reload_requested(&mut self) -> bool {
        self.reload_pressed
            .take()
            .is_some_and(|at| self.frame - at <= PATIENCE)
    }
    /// Stop the game and show why the scripts could not be loaded.
    pub fn report(&mut self, problem: &str) {
        self.report = match &self.font {
            Some(font) => font.wrap(problem),
            None => vec![],
        };
        self.open_menu(Page::Report)
    }
    /// Let the player feel something, if there is a controller for it.
    pub fn rumble(&mut self, kind: input::Rumble) {
        if self.settings.rumble {
            #[cfg(test)]
            self.felt.push(kind);
            self.pads.rumble(kind)
        }
    }
    pub fn pause_for_editor(&mut self) {
        self.pads.shake(false);
        if self.mouse_hidden
            && let Some(w) = &mut self.window
        {
            w.set_cursor_visibility(true);
            self.mouse_hidden = false;
        }
        if let Some(out) = &mut self.output {
            out.silence()
        }
    }
    pub fn resume_from_editor(&mut self) {
        self.deadline = Instant::now();
        self.escape_held = true;
        self.kept = u16::MAX;
        // F5 also ends the world editor.
        self.down = u16::MAX;
    }
    /// Change the window's title, or put the usual one back.
    pub fn title(&mut self, title: Option<String>) {
        self.own_title = title;
        self.show_title()
    }
    fn show_title(&mut self) {
        let Some(w) = &mut self.window else { return };
        match (&self.own_title, &self.renderer) {
            (Some(title), _) => w.set_title(title),
            (None, Some(r)) => w.set_title(&format!("{TITLE}   ({})", r.effect())),
            (None, None) => w.set_title(TITLE),
        }
    }
    /// Draw on the graphics card. A window can do without, a capture cannot.
    pub fn use_card(&mut self, effect: &str) -> Result {
        match Renderer::new(self.window.as_ref(), effect) {
            Ok(r) => self.renderer = Some(r),
            Err(e) if self.window.is_none() || e.starts_with("Unknown shader") => return Err(e),
            Err(e) => eprintln!("Drawing in software: {e}"),
        }
        self.show_title();
        Ok(())
    }
    /// Whether to draw the test reference.
    fn leave_card(&mut self, reason: &str) {
        eprintln!("Drawing in software from now on: {reason}");
        self.renderer = None;

        self.show_title()
    }
    /// Write the picture to target/frames.
    fn save_picture(&mut self, hw: &Devices) -> Result {
        let time = self.time();
        let (width, height, pixels) = match &mut self.renderer {
            Some(r) => r.capture(time)?,
            None => {
                let pixels = crate::render::raster::pixels(hw.picture())
                    .into_iter()
                    .flat_map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8]);
                (512, 448, pixels.collect())
            }
        };
        let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
        bytes.extend(pixels);
        std::fs::create_dir_all("target/frames").map_err(|e| e.to_string())?;
        std::fs::write(format!("target/frames/{time}.ppm"), bytes).map_err(|e| e.to_string())
    }
    /// Select side content even when the user turns widescreen on mid-scene.
    pub fn sides(&mut self, sides: renderer::Sides) {
        if let Some(r) = &mut self.renderer {
            r.sides = sides
        }
    }
    pub fn has_gpu(&self) -> bool {
        self.renderer.is_some()
    }
    pub fn wide(&self) -> bool {
        self.settings.wide && self.renderer.is_some()
    }
    /// Bring the picture and the window in line with the setting.
    fn apply_wide(&mut self) -> Result {
        let wide = self.wide();
        if let Some(r) = &mut self.renderer {
            r.set_wide(wide)?
        }
        if self.placed && !self.settings.fullscreen {
            self.reshape_window()
        }
        Ok(())
    }
    fn reshape_window(&self) {
        #[cfg(windows)]
        if let Some(w) = &self.window {
            density::reshape(
                w,
                if self.wide() {
                    [16, 9]
                } else {
                    [WIDTH as i32, HEIGHT as i32]
                },
            )
        }
    }
    /// Give the window its first size.
    fn place_window(&mut self) {
        self.placed = true;
        if let Some(w) = &mut self.window {
            w.update();
            #[cfg(windows)]
            density::fit(w, [1024, 896]);
            self.reshape_window();
            if self.settings.fullscreen
                && let Err(e) = self.set_fullscreen(true)
            {
                eprintln!("{e}");
                self.settings.fullscreen = false;
            }
        }
    }
    /// Use these settings from now on.
    pub fn set(&mut self, settings: Settings) -> Result {
        self.settings = settings;
        self.apply_wide()
    }
    /// Remember the settings in this file.
    pub fn keep_settings(&mut self, path: &'static str) {
        self.settings_file = Some(path)
    }
    fn save_settings(&self) -> Result {
        let Some(path) = self.settings_file else {
            return Ok(());
        };
        let effect = self.renderer.as_ref().map(Renderer::effect);
        std::fs::write(path, self.settings.to_text(effect)).map_err(|e| format!("{path}: {e}"))
    }

    fn open_menu(&mut self, page: Page) {
        let row = match (page, &self.renderer) {
            (Page::Shaders, Some(r)) => renderer::names().iter().position(|n| n == r.effect()),
            // Leaving by accident would lose progress.
            (Page::Exit, _) => Some(1),
            _ => None,
        };
        self.menu = Some(Menu {
            page,
            row: row.unwrap_or(0),
            note: String::new(),
        });
        println!(
            "{:5} {} menu",
            self.time(),
            if page == Page::Settings {
                "Settings"
            } else {
                page.title()
            }
        )
    }
    pub fn port_options(&mut self) {
        self.open_menu(Page::Settings);
    }

    fn set_fullscreen(&mut self, on: bool) -> Result {
        #[cfg(windows)]
        if let Some(w) = &self.window {
            density::fullscreen(w, &mut self.placement, on)?;
        }
        #[cfg(target_os = "macos")]
        if let Some(w) = &self.window {
            mac::fullscreen(w, on);
        }
        #[cfg(target_os = "linux")]
        if let Some(w) = &mut self.window {
            w.fullscreen(on)?;
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        if on {
            return Err("Fullscreen is unavailable on this platform".into());
        }
        self.settings.fullscreen = on;
        Ok(())
    }

    fn menu_rows(&self, page: Page) -> Vec<(String, String)> {
        let on = |on| if on { "on" } else { "off" }.to_string();
        let s = &self.settings;
        match page {
            Page::Settings => vec![
                (
                    "Display".into(),
                    if s.fullscreen {
                        "Borderless fullscreen"
                    } else {
                        "Windowed"
                    }
                    .into(),
                ),
                (
                    "16:9 widescreen".into(),
                    if self.renderer.is_some() {
                        on(s.wide)
                    } else {
                        "GPU required".into()
                    },
                ),
                (Page::Enhancements.title().into(), ">".into()),
                (Page::BugFixes.title().into(), ">".into()),
                (
                    "Gamepad".into(),
                    if !s.gamepad {
                        "off"
                    } else if self.pads.connected() {
                        "connected"
                    } else {
                        "on"
                    }
                    .into(),
                ),
                ("Rumble".into(), on(s.rumble)),
                ("Right stick cursor".into(), on(s.stick_cursor)),
                (Page::Gamepad.title().into(), ">".into()),
                (Page::Keyboard.title().into(), ">".into()),
                (
                    "Mouse cursor".into(),
                    if s.mouse_cursor { "always" } else { "on click" }.into(),
                ),
                (Page::Mouse.title().into(), ">".into()),
                ("Back".into(), String::new()),
            ],
            Page::Enhancements => vec![
                ("Instant text".into(), on(s.instant_text)),
                ("New topics are bold".into(), on(s.new_topics)),
                ("Quick item actions".into(), on(s.quick_items)),
                (
                    "Nightfall".into(),
                    if self.has_gpu() {
                        on(s.nightfall)
                    } else {
                        "GPU required".into()
                    },
                ),
                ("Back".into(), String::new()),
            ],
            Page::BugFixes => {
                let fixes = Fix::ALL.iter();
                let mut rows: Vec<_> = fixes
                    .map(|&(fix, name, _)| (name.into(), on(s.fixes(fix))))
                    .collect();
                rows.push(("Back".into(), String::new()));
                rows
            }
            Page::Mouse => {
                let mut rows: Vec<_> = input::MOUSE_ACTIONS
                    .into_iter()
                    .zip(s.bindings.mouse)
                    .map(|(action, button)| {
                        (
                            action.into(),
                            format!("{} click", input::MOUSE_BUTTONS[button]),
                        )
                    })
                    .collect();
                rows.push(("Reset defaults".into(), String::new()));
                rows.push(("Back".into(), String::new()));
                rows
            }
            Page::Keyboard | Page::Gamepad => {
                let mut rows = vec![];
                if page == Page::Keyboard {
                    let layout = format!("< {} >", s.bindings.layout());
                    rows.push(("Preset".to_string(), layout))
                }
                rows.extend(KEYS.iter().enumerate().map(|(i, (_, name))| {
                    let value = if page == Page::Keyboard {
                        format!("{:?}", s.bindings.keys[i])
                    } else {
                        input::BUTTONS[s.bindings.pad[i]].into()
                    };
                    let action = match *name {
                        "B" => "B  Interact",
                        "A" => "A  Weapon",
                        "X" => "X  Spell",
                        "Y" => "Y  Shortcut",
                        "Start" => "Start  Character",
                        "Select" => "Select  Party",
                        _ => name,
                    };
                    (action.to_string(), value)
                }));
                if page == Page::Gamepad {
                    rows.push(("Reset defaults".into(), String::new()));
                }
                rows.push(("Back".into(), String::new()));
                rows
            }
            Page::Report => {
                let lines = self.report.iter();
                lines.map(|l| (l.clone(), String::new())).collect()
            }
            Page::Exit => vec![
                ("Exit".into(), String::new()),
                ("Cancel".into(), String::new()),
            ],
            Page::Shaders => self
                .renderer
                .as_ref()
                .map(|r| {
                    renderer::names()
                        .into_iter()
                        .map(|name| {
                            let used = if name == r.effect() { "in use" } else { "" };
                            (name, used.into())
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn back(&mut self) {
        let parent_row = match self.menu.as_ref().map(|m| m.page) {
            Some(Page::Enhancements) => Some(2),
            Some(Page::BugFixes) => Some(3),
            Some(Page::Gamepad) => Some(7),
            Some(Page::Keyboard) => Some(8),
            Some(Page::Mouse) => Some(10),
            _ => None,
        };
        self.menu = parent_row.map(|row| Menu {
            page: Page::Settings,
            row,
            note: String::new(),
        });
    }

    fn use_menu(&mut self, edge: u16) {
        let Some(Menu { page, row, .. }) = self.menu else {
            return;
        };
        if edge & 0x2000 != 0 {
            self.back();
            return;
        }
        let rows = self.menu_rows(page);
        let count = rows.len().max(1);
        let confirm = edge & 0xd0c0 != 0;
        if confirm && (page == Page::Report || rows.is_empty()) {
            self.back();
            return;
        }
        let target = if confirm {
            row
        } else if edge & 0x400 != 0 {
            (row + 1) % count
        } else if edge & 0x800 != 0 {
            (row + count - 1) % count
        } else {
            row
        };
        if target != row {
            let menu = self.menu.as_mut().unwrap();
            menu.row = target;
            menu.note.clear();
            return;
        }
        let sideways = matches!(
            (page, row),
            (Page::Settings, 0..=1 | 4..=6 | 9)
                | (Page::Enhancements, 0..=3)
                | (Page::BugFixes, 0..FIXES)
                | (Page::Keyboard, 0)
        );
        if row >= rows.len() || !(confirm || sideways && edge & 0x300 != 0) {
            return;
        }
        if let Some(menu) = &mut self.menu {
            menu.note.clear()
        }
        let result = if page == Page::Keyboard && row == 0 {
            // Left goes back, anything else forward.
            self.switch_layout(confirm || edge & 0x200 == 0)
        } else {
            self.choose(page, row, &rows[row].0)
        };
        if let Err(e) = result {
            eprintln!("{e}");
            if let Some(menu) = &mut self.menu {
                menu.note = "Change failed. See console.".into()
            }
        }
    }

    fn switch_layout(&mut self, forward: bool) -> Result {
        self.settings.bindings.switch_layout(forward);
        // The key still held can now mean something different.
        self.down = u16::MAX;
        self.save_settings()
    }

    fn choose(&mut self, page: Page, row: usize, name: &str) -> Result {
        match (page, row) {
            (Page::Exit, 0) => {
                self.exit = true;
                return Ok(());
            }
            (Page::Settings, 0) => self.set_fullscreen(!self.settings.fullscreen)?,
            (Page::Settings, 1) => {
                if self.renderer.is_none() {
                    return Err("Wide screen needs a graphics card".into());
                }
                self.settings.wide ^= true;
                self.apply_wide()?;
                println!("{:5} Wide screen: {}", self.time(), self.settings.wide)
            }
            (Page::Settings, 2) => {
                self.open_menu(Page::Enhancements);
                return Ok(());
            }
            (Page::Enhancements, 0) => {
                self.settings.instant_text ^= true;
                println!(
                    "{:5} Instant text: {}",
                    self.time(),
                    self.settings.instant_text
                )
            }
            (Page::Enhancements, 1) => {
                self.settings.new_topics ^= true;
                println!("{:5} New topics: {}", self.time(), self.settings.new_topics)
            }
            (Page::Enhancements, 2) => {
                self.settings.quick_items ^= true;
                println!(
                    "{:5} Quick items: {}",
                    self.time(),
                    self.settings.quick_items
                )
            }
            (Page::Enhancements, 3) => {
                if !self.has_gpu() {
                    return Ok(());
                }
                self.settings.nightfall ^= true;
                println!("{:5} Nightfall: {}", self.time(), self.settings.nightfall)
            }
            (Page::Settings, 3) => {
                self.open_menu(Page::BugFixes);
                return Ok(());
            }
            (Page::BugFixes, 0..FIXES) => {
                self.settings.fixes[row] ^= true;
                println!("{:5} {name}: {}", self.time(), self.settings.fixes[row])
            }
            (Page::Settings, 4) => self.settings.gamepad ^= true,
            (Page::Settings, 5) => {
                self.settings.rumble ^= true;
                println!("{:5} Rumble: {}", self.time(), self.settings.rumble)
            }
            (Page::Settings, 6) => {
                self.settings.stick_cursor ^= true;
                println!(
                    "{:5} Right stick cursor: {}",
                    self.time(),
                    self.settings.stick_cursor
                )
            }
            (Page::Settings, 7) => {
                self.open_menu(Page::Gamepad);
                return Ok(());
            }
            (Page::Settings, 8) => {
                self.open_menu(Page::Keyboard);
                return Ok(());
            }
            (Page::Settings, 9) => {
                self.settings.mouse_cursor ^= true;
                println!(
                    "{:5} Mouse cursor always: {}",
                    self.time(),
                    self.settings.mouse_cursor
                )
            }
            (Page::Settings, 10) => {
                self.open_menu(Page::Mouse);
                return Ok(());
            }
            (Page::Keyboard, 1..=12) | (Page::Gamepad, 0..=11) | (Page::Mouse, 0..=2) => {
                // Ignore the keys used to open capture until they are released.
                self.binding = Some(
                    self.window
                        .as_ref()
                        .map(|w| w.get_keys())
                        .unwrap_or_default(),
                );
                return Ok(());
            }
            (Page::Mouse, 3) => self.settings.bindings.mouse = input::Bindings::default().mouse,
            (Page::Gamepad, 12) => self.settings.bindings.pad = input::Bindings::default().pad,
            (Page::Shaders, _) => {
                if let Some(r) = &mut self.renderer {
                    r.choose(name)?
                }
                println!("{:5} Shader: {name}", self.time());
                self.show_title()
            }
            _ => {
                self.back();
                return Ok(());
            }
        }
        self.save_settings()
    }

    fn bind(&mut self, key: Option<Key>, pad_edge: u16, escape: bool) {
        let Some(menu) = &mut self.menu else { return };
        if escape {
            self.binding = None;
            return;
        }
        match menu.page {
            Page::Keyboard => {
                let Some(k) = key.filter(|k| input::keys().contains(k)) else {
                    return;
                };
                self.settings.bindings.bind_key(menu.row - 1, k)
            }
            Page::Mouse => {
                let Some(button) = self.mouse.pressed else {
                    return;
                };
                input::assign(&mut self.settings.bindings.mouse, menu.row, button)
            }
            Page::Gamepad if pad_edge != 0 => input::assign(
                &mut self.settings.bindings.pad,
                menu.row,
                pad_edge.trailing_zeros() as usize,
            ),
            _ => return,
        }
        self.binding = None;
        if let Err(e) = self.save_settings() {
            eprintln!("{e}");
            self.menu.as_mut().unwrap().note = "Could not save bindings".into()
        }
    }
    /// The open menu as an image.
    fn menu_image(&self) -> Option<Image> {
        let (menu, font) = (self.menu.as_ref()?, self.font.as_ref()?);
        let rows = self.menu_rows(menu.page);
        let help = match (menu.page, rows.is_empty()) {
            (Page::Report, _) => "Enter continue    Esc back",
            (_, true) => "GPU required    Enter or Esc back",
            (Page::Keyboard, _) if self.binding.is_some() => "Press a key    Esc cancel",
            (Page::Gamepad, _) if self.binding.is_some() => "Press pad button   Esc cancel",
            (Page::Mouse, _) if self.binding.is_some() => "Click a button   Esc cancel",
            (Page::Keyboard, _) if menu.row == 0 => "Left/Right or Enter    Esc back",
            (Page::Exit, _) => "Unsaved progress is lost. Esc back",
            _ => "Enter confirm    Esc back",
        };
        let note = if menu.note.is_empty() {
            help
        } else {
            &menu.note
        };
        Some(overlay::paint(font, menu, &rows, note))
    }

    /// Show the picture last completed, and the menu if one is open. While the
    /// game stands still, the time goes on for shaders.
    fn show(&mut self, hw: &mut Devices, fast: bool) -> Result {
        if !self.placed {
            self.place_window()
        }
        let time = self.time();
        // Going fast, show one frame in eight.
        let capture = self.capture.contains(&time);
        let show = capture || !fast || time.is_multiple_of(8);
        let menu = self.menu_image();
        if let Some(r) = &mut self.renderer {
            if self.window.is_some() && time.is_multiple_of(30) {
                r.reload()
            }
            if show && (self.window.is_some() || capture) {
                r.set_overlay(menu.as_ref());
                #[cfg(target_os = "macos")]
                let size = self.window.as_ref().map_or((0, 0), mac::pixels);
                #[cfg(not(target_os = "macos"))]
                let size = self.window.as_ref().map_or((0, 0), Window::get_size);
                if let Err(e) = r.present(hw.picture(), time, size) {
                    self.leave_card(&e)
                }
            }
        }
        if capture {
            self.save_picture(hw)?
        }
        if let Some(w) = &mut self.window {
            if self.renderer.is_some() || !show {
                w.update()
            } else {
                self.pixels = crate::render::raster::pixels(hw.picture());
                if let Some(image) = &menu {
                    let (left, top) = (256 - image.width, 224 - image.height);
                    for y in 0..2 * image.height {
                        for x in 0..2 * image.width {
                            let [r, g, b, _] = image.pixels[y / 2 * image.width + x / 2];
                            self.pixels[(top + y) * 512 + left + x] =
                                u32::from_be_bytes([0, r, g, b])
                        }
                    }
                }
                #[cfg(target_os = "linux")]
                w.draw(&mut self.pixels)?;
                #[cfg(not(target_os = "linux"))]
                w.update_with_buffer(&self.pixels, 512, 448)
                    .map_err(|e| e.to_string())?
            }
        }
        Ok(())
    }
    /// Read the keyboard and --input, and wait until the frame is over. Returns
    /// the buttons that the game may see.
    fn buttons(&mut self, fast: bool) -> Result<u16> {
        let mut down = 0;
        let mut escape = false;
        let mut key = None;
        let mut pad_edge = 0;
        let mut toggle_fullscreen = false;
        let wide = self.wide();
        if let Some(w) = &mut self.window {
            #[cfg(target_os = "linux")]
            let editor_pressed = w.editor_pressed();
            #[cfg(not(target_os = "linux"))]
            let editor_pressed = w.is_key_pressed(Key::F8, minifb::KeyRepeat::No);
            if self.menu.is_none() && editor_pressed {
                self.editor_pressed = Some(self.frame)
            }
            escape = w.is_key_down(Key::Escape);
            if !w.is_open() {
                return Err(String::new());
            }
            if let Some(previous) = &mut self.binding {
                let held = w.get_keys();
                key = held
                    .iter()
                    .copied()
                    .find(|k| !previous.contains(k) && input::keys().contains(k));
                *previous = held;
            }
            #[cfg(target_os = "macos")]
            let active = mac::active(w);
            #[cfg(not(target_os = "macos"))]
            let active = w.is_active();
            toggle_fullscreen = self
                .menu_keys
                .fullscreen(active && self.binding.is_none(), |key| {
                    input::shortcut_key_down(w, key)
                });
            let pad = if active && (self.settings.gamepad || self.binding.is_some()) {
                let last = self.pads.held;
                let held = self.pads.poll(w);
                pad_edge = held & !last;
                if self.settings.gamepad { held } else { 0 }
            } else {
                0
            };
            down |= self.menu_keys.buttons(
                &self.settings.bindings,
                self.title_menu || self.game_menu || self.menu.is_some(),
                |k| w.is_key_down(k),
                pad,
            );
            if active {
                down |= self.mouse.poll(
                    w,
                    wide,
                    self.title_menu || self.game_menu || self.menu.is_some(),
                    &self.settings.bindings,
                );
                let directions = down & 0xf00;
                let settings = &self.settings;
                let stick = settings.gamepad && settings.stick_cursor && self.pads.connected();
                let stick = stick.then(|| self.pads.cursor_speed());
                self.mouse.always = settings.mouse_cursor;
                self.mouse.share(
                    directions,
                    directions & !self.down,
                    settings.bindings.buttons(|_| false, pad),
                    stick,
                );
            } else {
                self.mouse.leave()
            }
            let hidden = self.mouse.active && self.mouse.shape != 0 && self.menu.is_none();
            if hidden != self.mouse_hidden {
                w.set_cursor_visibility(!hidden);
                self.mouse_hidden = hidden;
            }
            let rumble = active && self.settings.gamepad && self.settings.rumble;
            self.pads.shake(rumble && self.menu.is_none());
            for (key, _, bit) in MENUS {
                // F5 can be bound to a button of the game, which then has it.
                if w.is_key_down(key) && !self.settings.bindings.keys.contains(&key) {
                    down |= bit
                }
            }
            self.deadline += Duration::from_secs_f64(1. / 60.0988);
            let now = Instant::now();
            if fast {
                self.deadline = now
            } else if self.deadline > now {
                std::thread::sleep(self.deadline - now)
            } else if now - self.deadline > Duration::from_millis(50) {
                self.deadline = now
            }
        }
        let time = self.time();
        for &(frame, buttons) in &self.events {
            if frame == time {
                down |= buttons
            }
        }
        // The desktop can also change fullscreen.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(w) = &self.window {
            #[cfg(target_os = "linux")]
            let fullscreen = w.is_fullscreen();
            #[cfg(target_os = "macos")]
            let fullscreen = mac::is_fullscreen(w);
            if fullscreen != self.settings.fullscreen {
                self.settings.fullscreen = fullscreen;
                self.save_settings()?;
            }
        }
        if toggle_fullscreen
            && let Err(e) = self
                .set_fullscreen(!self.settings.fullscreen)
                .and_then(|_| self.save_settings())
        {
            eprintln!("{e}");
        }
        self.route_buttons(down, escape, key, pad_edge)
    }

    fn route_buttons(
        &mut self,
        down: u16,
        escape: bool,
        key: Option<Key>,
        pad_edge: u16,
    ) -> Result<u16> {
        let edge = down & !self.down;
        self.down = down;
        let back = escape && !self.escape_held;
        self.escape_held = escape;
        if self.binding.is_some() {
            self.bind(key, pad_edge, back);
            self.kept = down;
            if self.binding.is_none() {
                // A just-assigned button can now mean something different.
                self.down = u16::MAX;
            }
            return Ok(0);
        }
        let was_open = self.menu.is_some();
        // Only the topmost menu gets Escape. Consume other presses on this
        // frame so Enter cannot activate a row on the page we return to.
        if back {
            self.kept = down;
            if was_open {
                self.back();
            } else if self.game_menu {
                // Debug and the game's lists take Select as Back.
                return Ok(0x2000);
            } else {
                self.open_menu(Page::Exit);
            }
            return Ok(0);
        }
        if edge & DEBUG != 0 {
            self.menu = None;
            self.debug_pressed = Some(self.frame)
        }
        if edge & RELOAD != 0 && self.menu.is_none() {
            self.reload_pressed = Some(self.frame)
        }
        for (bit, page) in [(SETTINGS, Page::Settings), (SHADERS, Page::Shaders)] {
            if edge & bit != 0 {
                match &self.menu {
                    Some(menu) if menu.page == page => self.menu = None,
                    _ => self.open_menu(page),
                }
            }
        }
        if was_open && self.menu.is_some() {
            if self.mouse.pressed == Some(0) && edge & 0x8000 != 0 {
                let menu = self.menu.as_ref().unwrap();
                let rows = self.menu_rows(menu.page).len();
                let w = self.window.as_ref().unwrap();
                let (size, mouse) = input::pointer(w);
                let hit = overlay::hit(
                    size,
                    mouse,
                    self.wide(),
                    self.renderer.is_some(),
                    rows,
                    menu,
                );
                if let Some(row) = hit {
                    self.menu.as_mut().unwrap().row = row;
                    self.use_menu(edge)
                }
            } else {
                self.use_menu(edge)
            }
        }
        if self.exit {
            return Err(String::new());
        }
        // What is held in a menu reaches the game only when pressed again.
        if was_open || self.menu.is_some() {
            self.kept = down
        }
        self.kept &= down;
        Ok(down & !self.kept & !MENU_BITS)
    }
    pub fn present(&mut self, hw: &mut Devices) -> Result {
        self.frame += 1;
        let fast = self
            .window
            .as_ref()
            .is_some_and(|w| w.is_key_down(Key::Tab));
        let sound = hw.mixed_audio();
        if let Some(out) = &mut self.output
            && !fast
        {
            out.queue(sound)
        }
        for s in &sound.samples {
            let level = s.left.unsigned_abs().max(s.right.unsigned_abs());
            self.peak = self.peak.max(level);
            self.audible += usize::from(level > 0)
        }
        hw.sound_mut().clear_audio_buffer();
        if self.renderer.is_some() && !hw.picture().drawable() {
            self.leave_card("the picture needs more than the renderer knows")
        }
        if self.sprite_shaders.iter().any(|&v| v != 0) {
            hw.style_sprites(&self.sprite_shaders)
        }
        self.show(hw, fast)?;
        let lit = hw.lit(self.window.is_none() && self.renderer.is_none() && !cfg!(test));
        self.visible += usize::from(lit);
        #[allow(unused_mut)]
        let mut next = self.buttons(fast)?;
        // The game stands still behind a menu.
        while self.menu.is_some() && self.time() < self.limit {
            self.paused += 1;
            if let Some(out) = &mut self.output {
                out.silence()
            }
            self.show(hw, false)?;
            next = self.buttons(false)?
        }
        self.pressed = next & !self.held;
        self.held = next;
        hw.set_buttons(next);
        if self.time() >= self.limit {
            return Err(String::new());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a desktop with a fullscreen-capable window manager"]
    fn linux_software_fallback() {
        // Disable Vulkan only in a child so other renderer tests can use it.
        if std::env::var("VK_DRIVER_FILES").as_deref() != Ok("/dev/null") {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .env("VK_DRIVER_FILES", "/dev/null")
                .args([
                    "--ignored",
                    "--exact",
                    "host::tests::linux_software_fallback",
                ])
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let mut host = Host::new(false, true, 1).unwrap();
        host.use_card("sharp").unwrap();
        assert!(host.renderer.is_none());
        host.set_fullscreen(true).unwrap();
        let window = host.window.as_mut().unwrap();
        assert!(window.is_fullscreen());
        window.draw(&mut host.pixels).unwrap();
        host.set_fullscreen(false).unwrap();
        assert!(!host.window.as_ref().unwrap().is_fullscreen());
    }

    #[test]
    fn enhancements_menu() {
        let mut h = Host::new(true, true, 100).unwrap();
        h.port_options();
        let rows = h.menu_rows(Page::Settings);
        assert_eq!(rows[0], ("Display".into(), "Windowed".into()));
        assert_eq!(rows[1].0, "16:9 widescreen");
        assert_eq!(rows[2].0, "Enhancements");
        let options = h.menu_rows(Page::Enhancements);
        assert_eq!(options[3], ("Nightfall".into(), "GPU required".into()));
        for (name, _) in &options[..4] {
            assert!(!rows.iter().any(|r| r.0 == *name));
        }
        for edge in [0x400, 0x400, 0x8000] {
            h.use_menu(edge);
        }
        assert!(
            h.menu
                .as_ref()
                .is_some_and(|m| m.page == Page::Enhancements && m.row == 0)
        );
        // Toggle with Right, Left and Confirm, then choose Back.
        for edge in [
            0x100, 0x400, 0x200, 0x400, 0x8000, 0x400, 0x8000, 0x400, 0x8000,
        ] {
            h.use_menu(edge);
        }
        assert!(h.settings.instant_text && h.settings.new_topics && h.settings.quick_items);
        assert!(!h.settings.nightfall);
        assert!(Settings::from_text(&h.settings.to_text(None)).0 == h.settings);
        assert!(
            h.menu
                .as_ref()
                .is_some_and(|m| m.page == Page::Settings && m.row == 2)
        );
    }

    #[test]
    fn bug_fixes_menu() {
        let mut h = Host::new(true, true, 100).unwrap();
        assert!(!h.settings.fixes.contains(&true));
        h.port_options();
        assert_eq!(h.menu_rows(Page::Settings)[3].0, "Bug fixes");
        for edge in [0x400, 0x400, 0x400, 0x8000] {
            h.use_menu(edge);
        }
        // Each has a switch of its own, which survives in the file.
        for (i, (fix, name, _)) in Fix::ALL.into_iter().enumerate() {
            let menu = h.menu.as_ref().unwrap();
            assert!(menu.page == Page::BugFixes && menu.row == i);
            assert_eq!(h.menu_rows(Page::BugFixes)[i], (name.into(), "off".into()));
            h.use_menu([0x100, 0x200, 0x8000][i % 3]);
            assert!(h.settings.fixes(fix));
            assert_eq!(h.settings.fixes.iter().filter(|&&on| on).count(), 1);
            assert!(Settings::from_text(&h.settings.to_text(None)).0 == h.settings);
            h.use_menu(0x8000);
            assert!(!h.settings.fixes(fix));
            h.use_menu(0x400);
        }
        // Back.
        h.use_menu(0x8000);
        let menu = h.menu.as_ref().unwrap();
        assert!(menu.page == Page::Settings && menu.row == 3);
    }

    #[test]
    fn port_options_capture_and_reset() {
        let mut h = Host::new(true, true, 100).unwrap();
        h.port_options();
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        {
            h.use_menu(0x100);
            assert!(h.settings.fullscreen);
            assert_eq!(h.menu_rows(Page::Settings)[0].1, "Borderless fullscreen");
        }
        let rows = h.menu_rows(Page::Settings);
        assert_eq!(
            rows[4..11].iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
            [
                "Gamepad",
                "Rumble",
                "Right stick cursor",
                "Gamepad bindings",
                "Keyboard bindings",
                "Mouse cursor",
                "Mouse bindings"
            ]
        );
        for row in 4..=7 {
            h.choose(Page::Settings, row, "").unwrap();
        }
        assert!(h.menu.as_ref().is_some_and(|m| m.page == Page::Gamepad));
        h.choose(Page::Gamepad, 0, "").unwrap();
        h.bind(None, 1 << 11, false);
        assert_eq!(h.settings.bindings.pad[0], 11);
        h.back();
        assert!(h.menu.as_ref().is_some_and(|m| m.row == 7));
        h.use_menu(0x400);
        h.use_menu(0x8000);
        assert!(h.menu.as_ref().is_some_and(|m| m.page == Page::Keyboard));
        h.menu.as_mut().unwrap().row = 1;
        h.choose(Page::Keyboard, 1, "").unwrap();
        h.bind(Some(Key::K), 0, false);
        assert!(h.binding.is_none());
        assert_eq!(h.settings.bindings.keys[0], Key::K);
        h.back();
        // Move down to Mouse cursor, change it with Right, then open Mouse bindings.
        for edge in [0x400, 0x100, 0x400, 0x8000] {
            h.use_menu(edge);
        }
        assert!(h.menu.as_ref().is_some_and(|m| m.page == Page::Mouse));
        h.choose(Page::Mouse, 0, "").unwrap();
        h.bind(None, 0, false);
        assert!(h.binding.is_some());
        h.mouse.pressed = Some(2);
        h.bind(None, 0, false);
        assert!(h.binding.is_none());
        assert_eq!(h.settings.bindings.mouse, [2, 1, 0]);
        assert!(Settings::from_text(&h.settings.to_text(None)).0 == h.settings);
        h.choose(Page::Mouse, 3, "").unwrap();
        assert_eq!(h.settings.bindings.mouse, [0, 1, 2]);
        h.back();
        assert!(h.menu.as_ref().is_some_and(|m| m.row == 10));
        assert_eq!(h.settings.bindings.pad[0], 11);
        assert!(!h.settings.gamepad && !h.settings.mouse_cursor);
        assert!(!h.settings.rumble);
        assert!(h.settings.stick_cursor);
        assert!(Settings::from_text(&h.settings.to_text(None)).0 == h.settings);
        h.choose(Page::Gamepad, 12, "").unwrap();
        assert_eq!(h.settings.bindings.pad, input::Bindings::default().pad);
        assert_eq!(h.settings.bindings.keys[0], Key::K);
        h.open_menu(Page::Keyboard);
        assert_eq!(h.menu_rows(Page::Keyboard)[0].1, "< Custom >");
        for (edge, name) in [
            (0x100, "Arrow keys"),
            (0x100, "WASD"),
            (0x8000, "Custom"),
            (0x200, "WASD"),
        ] {
            h.use_menu(edge);
            assert_eq!(h.menu_rows(Page::Keyboard)[0].1, format!("< {name} >"));
            assert!(Settings::from_text(&h.settings.to_text(None)).0 == h.settings);
        }
        h.choose(Page::Keyboard, 13, "").unwrap();
        assert!(h.menu.as_ref().is_some_and(|m| m.row == 8));
    }
    #[test]
    fn escape_only_backs_out_of_the_top_menu() {
        let mut h = Host::new(true, true, 100).unwrap();
        h.game_menu = true; // Debug underneath Port Options.
        h.open_menu(Page::Keyboard);
        h.menu.as_mut().unwrap().row = 1;
        let press = |h: &mut Host, enter, esc| {
            let down =
                h.menu_keys
                    .buttons(&h.settings.bindings, true, |k| enter && k == Key::Enter, 0);
            h.route_buttons(down, esc, None, 0).unwrap()
        };
        assert_eq!(press(&mut h, true, false), 0);
        assert!(h.binding.is_some());
        press(&mut h, false, true);
        assert!(h.binding.is_none());
        press(&mut h, false, true);
        assert!(h.menu.as_ref().unwrap().page == Page::Keyboard);
        press(&mut h, false, false);
        press(&mut h, true, true);
        let menu = h.menu.as_ref().unwrap();
        assert!(menu.page == Page::Settings && menu.row == 8);
        press(&mut h, false, false);
        assert_eq!(press(&mut h, false, true), 0);
        assert!(h.menu.is_none());
        assert_eq!(press(&mut h, false, true), 0);
        press(&mut h, false, false);
        assert_eq!(press(&mut h, true, true), 0x2000);
        h.game_menu = false;
        assert_eq!(press(&mut h, true, true), 0);
        assert!(h.menu.is_none());
        press(&mut h, false, false);
        press(&mut h, false, true);
        assert!(h.menu.as_ref().unwrap().page == Page::Exit);
    }

    #[test]
    fn enter_dismisses_informational_pages() {
        let mut h = Host::new(true, true, 100).unwrap();
        for page in [Page::Report, Page::Shaders] {
            h.open_menu(page);
            h.use_menu(0x8000);
            assert!(h.menu.is_none());
        }
    }

    #[test]
    fn exit_asks_first() {
        // Press these on a new exit menu, one per frame.
        let play = |presses: &[u16]| {
            let mut h = Host::new(true, true, 100).unwrap();
            h.open_menu(Page::Exit);
            h.events = presses.iter().copied().enumerate().collect();
            for _ in presses {
                if let Err(e) = h.buttons(false) {
                    assert!(e.is_empty());
                    return (true, h.menu.is_some());
                }
                h.frame += 1
            }
            (false, h.menu.is_some())
        };
        assert_eq!(play(&[0, 0x800, 0]), (false, true));
        // Cancel comes first. Going back is the same.
        assert_eq!(play(&[0x8000, 0]), (false, false));
        assert_eq!(play(&[0x2000, 0]), (false, false));
        assert!(play(&[0x800, 0x8000]).0);
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn widescreen_opening() {
        use crate::devices::picture::MARGIN;
        let mut renderer = Renderer::new(None, "sharp").unwrap();
        for frame in [210, 300, 2100, 3800] {
            let mut host = Host::new(true, true, frame).unwrap();
            host.renderer = Some(renderer);
            host.set(Settings {
                wide: true,
                ..Default::default()
            })
            .unwrap();
            let mut game = crate::test_game(frame);
            game.host = host;
            assert_eq!(game.run(), Err(String::new()));
            renderer = game.host.renderer.take().unwrap();
            let picture = game.devices.picture();
            renderer.present(picture, frame, (0, 0)).unwrap();
            let (width, _, wide) = renderer.capture(frame).unwrap();
            renderer.set_wide(false).unwrap();
            renderer.present(picture, frame, (0, 0)).unwrap();
            let (original, _, center) = renderer.capture(frame).unwrap();
            let margin = 12 * MARGIN as usize;
            let mut lit = [0; 2];
            for (row, expected) in wide
                .chunks_exact(3 * width as usize)
                .zip(center.chunks_exact(3 * original as usize))
            {
                let (left, rest) = row.split_at(margin);
                let (middle, right) = rest.split_at(expected.len());
                assert!(middle == expected, "center changed at frame {frame}");
                for (i, side) in [left, right].into_iter().enumerate() {
                    lit[i] += side.iter().filter(|&&c| c != 0).count();
                    if frame <= 300 {
                        assert!(side.chunks_exact(3).all(|p| p == &expected[..3]));
                    }
                }
            }
            assert!(
                lit.iter().all(|&n| (n > 0) == (frame != 2100)),
                "frame {frame}: {lit:?}"
            );
        }
    }

    #[test]
    fn settings_survive_a_file() {
        for wide in [false, true] {
            for instant_text in [false, true] {
                let settings = Settings {
                    wide,
                    instant_text,
                    nightfall: !wide,
                    ..Default::default()
                };
                let (read, shader) = Settings::from_text(&settings.to_text(Some("crt")));
                assert!(read == settings && shader.as_deref() == Some("crt"))
            }
        }
        // Anything else is left out.
        let (read, shader) = Settings::from_text("wide=maybe\nnonsense\n\ntext=instant");
        assert!(!read.wide && read.instant_text && shader.is_none())
    }
}
