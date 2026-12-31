//! Physical inputs mapped to the twelve game buttons in host::KEYS order.
use super::Window;
use crate::devices::picture::{HEIGHT, MARGIN, WIDTH};
use crate::host::KEYS;
use minifb::{Key, MouseButton};
use std::time::{Duration, Instant};

pub const BUTTONS: [&str; 16] = [
    "D-pad up",
    "D-pad down",
    "D-pad left",
    "D-pad right",
    "Start",
    "Back",
    "Left stick",
    "Right stick",
    "LB",
    "RB",
    "LT",
    "RT",
    "A",
    "B",
    "X",
    "Y",
];
pub const MOUSE_ACTIONS: [&str; 3] = ["Hand", "Weapon", "Magic"];
pub const MOUSE_BUTTONS: [&str; 3] = ["Left", "Right", "Middle"];
/// Keyboard layouts to choose from, in host::KEYS order. The first is the default.
pub const KEY_PRESETS: [(&str, [Key; 12]); 2] = [
    (
        "Arrow keys",
        [
            KEYS[0].0, KEYS[1].0, KEYS[2].0, KEYS[3].0, KEYS[4].0, KEYS[5].0, KEYS[6].0, KEYS[7].0,
            KEYS[8].0, KEYS[9].0, KEYS[10].0, KEYS[11].0,
        ],
    ),
    (
        "WASD",
        [
            Key::E,
            Key::Space,
            Key::RightShift,
            Key::Enter,
            Key::W,
            Key::S,
            Key::A,
            Key::D,
            Key::Q,
            Key::R,
            Key::Z,
            Key::X,
        ],
    ),
];
const DEFAULT_PAD: [usize; 12] = [12, 14, 5, 4, 0, 1, 2, 3, 13, 15, 8, 9];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bindings {
    pub keys: [Key; 12],
    /// The player's last own layout, kept while a preset is in use.
    pub custom: Option<[Key; 12]>,
    pub pad: [usize; 12],
    pub mouse: [usize; 3],
}
impl Default for Bindings {
    fn default() -> Self {
        Self {
            keys: KEY_PRESETS[0].1,
            custom: None,
            pad: DEFAULT_PAD,
            mouse: [0, 1, 2],
        }
    }
}

pub fn assign<T: Copy + PartialEq>(keys: &mut [T], row: usize, key: T) {
    if let Some(i) = keys.iter().position(|k| *k == key) {
        keys.swap(row, i)
    } else {
        keys[row] = key
    }
}

// Only offer keys which can also be loaded from the settings file.
pub fn keys() -> &'static [Key] {
    use Key::*;
    &[
        Key0,
        Key1,
        Key2,
        Key3,
        Key4,
        Key5,
        Key6,
        Key7,
        Key8,
        Key9,
        A,
        B,
        C,
        D,
        E,
        F,
        G,
        H,
        I,
        J,
        K,
        L,
        M,
        N,
        O,
        P,
        Q,
        R,
        S,
        T,
        U,
        V,
        W,
        X,
        Y,
        Z,
        F4,
        F5,
        F6,
        F7,
        F9,
        F10,
        F12,
        Down,
        Left,
        Right,
        Up,
        Apostrophe,
        Backquote,
        Backslash,
        Comma,
        Equal,
        LeftBracket,
        Minus,
        Period,
        RightBracket,
        Semicolon,
        Slash,
        Backspace,
        Delete,
        End,
        Enter,
        Home,
        Insert,
        PageDown,
        PageUp,
        Space,
        LeftShift,
        RightShift,
        LeftCtrl,
        RightCtrl,
        NumPad0,
        NumPad1,
        NumPad2,
        NumPad3,
        NumPad4,
        NumPad5,
        NumPad6,
        NumPad7,
        NumPad8,
        NumPad9,
        NumPadDot,
        NumPadSlash,
        NumPadAsterisk,
        NumPadMinus,
        NumPadPlus,
        NumPadEnter,
    ]
}
impl Bindings {
    fn preset(&self) -> Option<usize> {
        KEY_PRESETS.iter().position(|p| p.1 == self.keys)
    }
    pub fn layout(&self) -> &'static str {
        self.preset().map_or("Custom", |i| KEY_PRESETS[i].0)
    }
    fn keep_custom(&mut self) {
        if self.preset().is_none() {
            self.custom = Some(self.keys)
        }
    }
    pub fn bind_key(&mut self, row: usize, key: Key) {
        assign(&mut self.keys, row, key);
        self.keep_custom()
    }
    /// Go to the next or previous layout. The player's own comes after the presets.
    pub fn switch_layout(&mut self, forward: bool) {
        let layouts: Vec<_> = KEY_PRESETS.iter().map(|p| p.1).chain(self.custom).collect();
        let count = layouts.len();
        let at = self.preset().unwrap_or(count - 1);
        let step = if forward { 1 } else { count - 1 };
        self.keys = layouts[(at + step) % count]
    }
    pub fn load(&mut self, text: &str) {
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let Some((device, action)) = name.trim().split_once('.') else {
                continue;
            };
            if device == "mouse" {
                if let Some(row) = MOUSE_ACTIONS.iter().position(|&a| a == action)
                    && let Some(i) = MOUSE_BUTTONS.iter().position(|&b| b == value.trim())
                {
                    assign(&mut self.mouse, row, i);
                }
                continue;
            }
            let Some(row) = KEYS.iter().position(|k| k.1 == action) else {
                continue;
            };
            match device {
                "key" | "custom" => {
                    if let Some(&k) = keys().iter().find(|k| format!("{k:?}") == value.trim()) {
                        let layout = if device == "key" {
                            &mut self.keys
                        } else {
                            self.custom.get_or_insert(KEY_PRESETS[0].1)
                        };
                        assign(layout, row, k)
                    }
                }
                "pad" => {
                    if let Some(i) = BUTTONS.iter().position(|b| *b == value.trim()) {
                        assign(&mut self.pad, row, i)
                    }
                }
                _ => {}
            }
        }
        self.keep_custom()
    }
    pub fn write(&self, out: &mut String) {
        use std::fmt::Write;
        for (action, button) in MOUSE_ACTIONS.into_iter().zip(self.mouse) {
            writeln!(out, "mouse.{action}={}", MOUSE_BUTTONS[button]).unwrap();
        }
        for (i, (_, name)) in KEYS.iter().enumerate() {
            writeln!(out, "key.{name}={:?}", self.keys[i]).unwrap();
            writeln!(out, "pad.{name}={}", BUTTONS[self.pad[i]]).unwrap();
            if let Some(custom) = self.custom {
                writeln!(out, "custom.{name}={:?}", custom[i]).unwrap();
            }
        }
    }
    pub fn buttons(&self, pressed: impl Fn(Key) -> bool, pad: u16) -> u16 {
        let mut down = 0;
        for (i, &key) in self.keys.iter().enumerate() {
            if pressed(key) || pad & (1 << self.pad[i]) != 0 {
                down |= 0x8000 >> i;
            }
        }
        if self.keys[2] == Key::RightShift
            && !self.keys.contains(&Key::LeftShift)
            && pressed(Key::LeftShift)
        {
            down |= 0x2000;
        }
        down
    }
}

/// Reserve physical arrows for navigation until release. An arrow assigned
/// to Start, for example, must not confirm a row or open a menu on exit.
/// Enter pressed in a menu is B until release, whatever it is bound to. Pressed
/// before, it keeps its binding: opening a menu with it must not confirm a row.
#[derive(Default)]
pub(super) struct MenuKeys {
    held: u16,
    enter: [bool; 2],
    confirm: [bool; 2],
    fullscreen_enter: [bool; 2],
}

const ENTER: [Key; 2] = [Key::Enter, Key::NumPadEnter];

pub(super) fn shortcut_key_down(window: &Window, key: Key) -> bool {
    // minifb 0.28 skips both Alt scancodes on Windows.
    #[cfg(windows)]
    if matches!(key, Key::LeftAlt | Key::RightAlt) {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetKeyState(key: i32) -> i16;
        }
        const VK_LMENU: i32 = 0xa4;
        const VK_RMENU: i32 = 0xa5;
        let vk = if key == Key::LeftAlt {
            VK_LMENU
        } else {
            VK_RMENU
        };
        // SAFETY: both virtual keys are valid. The high bit means pressed.
        return unsafe { GetKeyState(vk) < 0 };
    }
    window.is_key_down(key)
}

impl MenuKeys {
    /// Reserve Enter until release, even if Alt is released first. Call
    /// before buttons so enter still describes the previous frame.
    pub fn fullscreen(&mut self, enabled: bool, pressed: impl Fn(Key) -> bool) -> bool {
        let alt = pressed(Key::LeftAlt) || pressed(Key::RightAlt);
        let mut toggle = false;
        for (i, key) in ENTER.into_iter().enumerate() {
            if !pressed(key) {
                self.fullscreen_enter[i] = false;
            } else if enabled && alt && !self.enter[i] && !self.fullscreen_enter[i] {
                self.fullscreen_enter[i] = true;
                toggle = true;
            }
        }
        toggle
    }

    pub fn buttons(
        &mut self,
        bindings: &Bindings,
        menu: bool,
        pressed: impl Fn(Key) -> bool,
        pad: u16,
    ) -> u16 {
        let pressed = |key| {
            pressed(key)
                && !ENTER
                    .iter()
                    .zip(self.fullscreen_enter)
                    .any(|(&k, used)| used && k == key)
        };
        for (i, key) in ENTER.into_iter().enumerate() {
            let down = pressed(key);
            self.confirm[i] = down && if self.enter[i] { self.confirm[i] } else { menu };
            self.enter[i] = down;
        }
        let confirm = self.confirm;
        let pressed = |key| pressed(key) && !ENTER.iter().zip(confirm).any(|(&k, c)| c && k == key);
        let confirm = if confirm.contains(&true) { 0x8000 } else { 0 };
        if !menu && self.held == 0 {
            return bindings.buttons(pressed, pad) | confirm;
        }
        let arrows = &KEYS[4..8];
        let mut down = 0;
        for (i, &(key, _)) in arrows.iter().enumerate() {
            if pressed(key) {
                down |= 0x0800 >> i;
            }
        }
        self.held = if menu { down } else { self.held & down };
        let bound = bindings.buttons(
            |key| {
                pressed(key)
                    && !arrows
                        .iter()
                        .enumerate()
                        .any(|(i, &(arrow, _))| key == arrow && self.held & (0x0800 >> i) != 0)
            },
            pad,
        );
        confirm | if menu { bound | down } else { bound }
    }
}

#[repr(C)]
#[derive(Default)]
pub(super) struct State {
    pub packet: u32,
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub x: i16,
    pub y: i16,
    pub right_x: i16,
    pub right_y: i16,
}
impl State {
    pub fn buttons(&self) -> u16 {
        let mut buttons = self.buttons & !0xc00;
        // The left stick follows the D-pad. Keep the centre dead zone quiet.
        for (held, bit) in [
            (self.y > 15000, 1),
            (self.y < -15000, 2),
            (self.x < -15000, 4),
            (self.x > 15000, 8),
            (self.left_trigger > 100, 1024),
            (self.right_trigger > 100, 2048),
        ] {
            if held {
                buttons |= bit
            }
        }
        buttons
    }
}

/// How far the right stick moves the cursor in a tick, in 1/256 pixels. A light
/// push is for small steps.
fn cursor_speed([x, y]: [i16; 2]) -> [i16; 2] {
    const REST: f32 = 8000.;
    const FASTEST: f32 = 1024.;
    let (x, y) = (f32::from(x), f32::from(y));
    let length = x.hypot(y);
    if length <= REST {
        return [0, 0];
    }
    let push = ((length - REST) / (32767. - REST)).min(1.);
    // Up is positive on a stick.
    [x, -y].map(|v| (v / length * push * push * FASTEST) as i16)
}
/// Of two sticks, the one pushed further.
pub(super) fn further(a: [i16; 2], b: [i16; 2]) -> [i16; 2] {
    let length = |s: [i16; 2]| s.map(|v| i64::from(v).pow(2)).iter().sum::<i64>();
    if length(b) > length(a) { b } else { a }
}

/// What the player feels in the controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rumble {
    Shot,
    Hit,
}
impl Rumble {
    const ALL: [Self; 2] = [Self::Shot, Self::Hit];
    /// Strength of the heavy and the light motor, and for how long.
    fn pulse(self) -> ([u16; 2], Duration) {
        match self {
            Self::Shot => ([0x3000, 0xa000], Duration::from_millis(100)),
            Self::Hit => ([0xc000, 0x6000], Duration::from_millis(220)),
        }
    }
}

#[derive(Default)]
pub struct Pads {
    slots: u8,
    #[cfg(target_os = "linux")]
    controllers: Vec<sdl2::controller::GameController>,
    scan: Option<Instant>,
    #[cfg(windows)]
    others: Option<super::pads::Others>,
    pub held: u16,
    /// Position of the right stick.
    right: [i16; 2],
    /// When each kind of rumble ends.
    rumbles: [Option<Instant>; Rumble::ALL.len()],
    /// What the motors were last told.
    motors: [u16; 2],
}
impl Drop for Pads {
    fn drop(&mut self) {
        if self.motors != [0; 2] {
            self.shake(false);
            // Other threads pass it on, and end with the program.
            std::thread::sleep(Duration::from_millis(30))
        }
    }
}
impl Pads {
    pub fn rumble(&mut self, kind: Rumble) {
        self.rumbles[kind as usize] = Some(Instant::now() + kind.pulse().1)
    }
    /// The strongest of what goes on at this time.
    fn strength(&self, now: Instant) -> [u16; 2] {
        Rumble::ALL
            .into_iter()
            .filter(|&kind| self.rumbles[kind as usize].is_some_and(|end| now < end))
            .map(|kind| kind.pulse().0)
            .fold([0; 2], |[a, b], [c, d]| [a.max(c), b.max(d)])
    }
    /// Start and stop the motors. To be called in every frame. If rumble is not
    /// allowed, what goes on is forgotten.
    pub fn shake(&mut self, allowed: bool) {
        if !allowed {
            self.rumbles = Default::default()
        }
        let motors = self.strength(Instant::now());
        if motors == self.motors {
            return;
        }
        self.motors = motors;
        for slot in (0..4).filter(|slot| self.slots & (1 << slot) != 0) {
            #[cfg(target_os = "linux")]
            if let Some(pad) = self.controllers.get_mut(slot as usize) {
                // Bound each pulse even if the game stops polling.
                let _ = pad.set_rumble(motors[0], motors[1], 250);
            }
            #[cfg(not(target_os = "linux"))]
            shake(slot, motors)
        }
        #[cfg(windows)]
        if let Some(others) = &self.others {
            others.rumble(motors)
        }
    }
    pub fn cursor_speed(&self) -> [i16; 2] {
        cursor_speed(self.right)
    }
    pub fn connected(&self) -> bool {
        #[cfg(windows)]
        if self.others.as_ref().is_some_and(|o| o.connected()) {
            return true;
        }
        self.slots != 0
    }
    #[cfg_attr(not(windows), allow(unused_variables))]
    pub fn poll(&mut self, window: &Window) -> u16 {
        let scan = self
            .scan
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if scan {
            #[cfg(target_os = "linux")]
            window.scan_pads(&mut self.controllers);
            self.scan = Some(Instant::now())
        }
        let mut held = 0;
        let mut right = [0; 2];
        for slot in 0..4 {
            if !scan && self.slots & (1 << slot) == 0 {
                continue;
            }
            #[cfg(target_os = "linux")]
            let state = self
                .controllers
                .get(slot as usize)
                .and_then(super::linux::read);
            #[cfg(not(target_os = "linux"))]
            let state = read(slot);
            if let Some(state) = state {
                self.slots |= 1 << slot;
                held |= state.buttons();
                right = further(right, [state.right_x, state.right_y])
            } else {
                self.slots &= !(1 << slot)
            }
        }
        #[cfg(windows)]
        {
            let others = self
                .others
                .get_or_insert_with(|| super::pads::Others::start(window.get_window_handle()));
            held |= others.held();
            right = further(right, others.right())
        }
        self.held = held;
        self.right = right;
        held
    }
}
#[cfg(windows)]
fn read(index: u32) -> Option<State> {
    #[link(name = "Xinput9_1_0")]
    unsafe extern "system" {
        fn XInputGetState(index: u32, state: *mut State) -> u32;
    }
    let mut state = State::default();
    // SAFETY: State has the Windows XINPUT_STATE layout and is writable.
    (unsafe { XInputGetState(index, &mut state) } == 0).then_some(state)
}
#[cfg(target_os = "macos")]
use super::mac::{read, shake};
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn read(_: u32) -> Option<State> {
    None
}
#[cfg(windows)]
fn shake(index: u32, motors: [u16; 2]) {
    #[link(name = "Xinput9_1_0")]
    unsafe extern "system" {
        fn XInputSetState(index: u32, motors: *const [u16; 2]) -> u32;
    }
    // SAFETY: XINPUT_VIBRATION is the speed of the left and the right motor. It
    // is only read. For a pad that is gone, the call fails.
    unsafe { XInputSetState(index, &motors) };
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn shake(_: u32, _: [u16; 2]) {}

#[derive(Default)]
pub struct Mouse {
    pub shape: u16,
    /// Beside the original's screen, columns are below 0 or above 255.
    pub position: Option<[i16; 2]>,
    /// A wide picture shows more of the scene at its sides, so aiming there works.
    pub sides: bool,
    pub active: bool,
    /// The mouse was the last to aim. It may have left the picture since.
    aims: bool,
    /// How far the right stick moves the cursor in each tick.
    pub stick: [i16; 2],
    /// The game goes on while the cursor is out, so the player can walk.
    pub free: bool,
    /// Directions walk and do not move the cursor. Only counts while free.
    pub walks: bool,
    /// The right stick moves the cursor.
    pub stick_on: bool,
    /// The setting that keeps the hand out while the mouse aims.
    pub always: bool,
    /// The hand is out by itself, not because the player asked for it.
    pub roams: bool,
    /// The cursor has a place in this scene to come back to.
    pub placed: bool,
    down: [bool; 3],
    held: [u16; 3],
    pub pressed: Option<usize>,
}

fn position(
    (w, h): (usize, usize),
    (x, y): (f32, f32),
    wide: bool,
    sides: bool,
) -> Option<[i16; 2]> {
    if w == 0 || h == 0 {
        return None;
    }
    let margin = if wide { MARGIN as f32 } else { 0. };
    let width = WIDTH as f32 + 2. * margin;
    let columns = crate::devices::picture::display_width(wide);
    let scale = (w as f32 / columns).min(h as f32 / HEIGHT as f32);
    let convert = |p: f32, size: usize, base: f32, extent: f32| {
        let shown = (extent * scale).round().max(1.);
        (p - ((size as f32 - shown) / 2.).floor()) * base / shown
    };
    let x = convert(x, w, width, columns) - margin;
    let y = convert(y, h, HEIGHT as f32, HEIGHT as f32);
    let beside = if sides { margin } else { 0. };
    if !(-beside..WIDTH as f32 + beside).contains(&x) || !(0.0..HEIGHT as f32).contains(&y) {
        return None;
    }
    Some([x.floor() as i16, y as i16])
}
pub(super) type Pointer = ((usize, usize), Option<(f32, f32)>);
#[cfg(target_os = "macos")]
pub(super) use super::mac::pointer;
#[cfg(target_os = "linux")]
pub(super) fn pointer(w: &Window) -> Pointer {
    w.pointer()
}
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn pointer(w: &Window) -> Pointer {
    (
        w.get_size(),
        w.get_unscaled_mouse_pos(minifb::MouseMode::Discard),
    )
}

impl Mouse {
    pub fn poll(&mut self, w: &Window, wide: bool, menu: bool, bindings: &Bindings) -> u16 {
        let (size, mouse) = pointer(w);
        let at = mouse.and_then(|xy| position(size, xy, wide, self.sides));
        if at != self.position {
            self.active = at.is_some();
            self.aims |= self.active;
            self.position = at;
        }
        let buttons = [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
            .map(|b| w.get_mouse_down(b));
        self.update(buttons, menu, bindings)
    }
    fn update(&mut self, buttons: [bool; 3], menu: bool, bindings: &Bindings) -> u16 {
        // Capture physical presses even outside the central play area. A held
        // button keeps its action across cursor, menu and binding changes.
        self.pressed = None;
        for (i, down) in buttons.into_iter().enumerate() {
            if !down || self.position.is_none() {
                self.held[i] = 0;
            }
            if down && !self.down[i] {
                self.pressed.get_or_insert(i);
                if self.position.is_some() {
                    self.active = true;
                    self.aims = true;
                    self.held[i] = if menu {
                        [0x8000, 0x2000, 0][i]
                    } else {
                        let [hand, weapon, magic] = bindings.mouse;
                        match i {
                            _ if i == hand => 0x8000,
                            _ if i == weapon => 0x80,
                            _ if i == magic => 0x40,
                            _ => unreachable!(),
                        }
                    };
                }
            }
        }
        self.down = buttons;
        self.held[0] | self.held[1] | self.held[2]
    }
    /// Forget the mouse, as when another window is in front.
    pub fn leave(&mut self) {
        *self = Self {
            shape: self.shape,
            free: self.free,
            walks: self.walks,
            roams: self.roams,
            placed: self.placed,
            ..Default::default()
        }
    }
    /// Decide whether directions walk or move the cursor. They walk if the mouse
    /// or the right stick aims. Those of a controller are also in `pad`, and
    /// `new` has those not held before.
    pub fn share(&mut self, directions: u16, new: u16, pad: u16, stick: Option<[i16; 2]>) {
        self.stick_on = stick.is_some();
        self.stick = stick.unwrap_or_default();
        let out = self.shape != 0;
        if out && self.stick != [0, 0] {
            (self.active, self.aims) = (false, false)
        }
        if directions == 0 {
            return;
        }
        let from_pad = directions & pad != 0;
        self.walks = self.free && (self.stick_on || self.aims && !from_pad);
        // Keys go together with a mouse that always aims.
        let keep = self.always && !from_pad;
        // Without the cursor, a direction still held must not undo a click.
        if if out { !self.walks } else { new != 0 && !keep } {
            self.active = false;
            self.aims &= keep
        }
    }
    /// Whether the hand should be out whenever nothing else is.
    pub fn always_out(&self) -> bool {
        self.stick_on || self.always && self.aims
    }
    /// First and last column for the cursor.
    pub fn reach(&self) -> [i32; 2] {
        let more = if self.sides { MARGIN } else { 0 };
        [3 - more, 239 + more]
    }
    /// Column and row that the mouse points at, in 1/256 pixels.
    pub fn target(&self) -> Option<(i32, u16)> {
        if !self.active {
            return None;
        }
        let [x, y] = self.position?;
        let (dx, dy) = if self.shape == crate::play::cursor::WEAPON {
            (7, 6)
        } else {
            (0, 0)
        };
        let [start, end] = self.reach();
        Some((
            i32::from(x - dx).clamp(start, end) << 8,
            ((y - dy).clamp(3, 206) as u16) << 8,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fullscreen_does_not_start_or_confirm() {
        for (alt, enter) in [
            (Key::LeftAlt, Key::Enter),
            (Key::RightAlt, Key::NumPadEnter),
        ] {
            let mut keys = MenuKeys::default();
            let mut frame = |held: &[Key], menu, enabled| {
                let pressed = |key| held.contains(&key);
                let toggle = keys.fullscreen(enabled, pressed);
                (toggle, keys.buttons(&Bindings::default(), menu, pressed, 0))
            };
            assert_eq!(frame(&[Key::LeftCtrl, enter], true, true), (false, 0x8000));
            frame(&[], false, true);
            assert_eq!(frame(&[alt, enter], false, true), (true, 0));
            assert_eq!(frame(&[alt, enter], true, true), (false, 0));
            assert_eq!(frame(&[enter], true, true), (false, 0));
            assert_eq!(frame(&[], true, true), (false, 0));
            assert_eq!(frame(&[enter], true, true), (false, 0x8000));
            assert!(!frame(&[alt, enter], true, true).0);
            frame(&[], false, true);
            assert!(!frame(&[alt, enter], false, false).0);
        }
    }

    #[test]
    fn menu_arrows_and_bound_directions() {
        let mut b = Bindings::default();
        b.load("key.Up=W\nkey.Down=S\nkey.Left=A\nkey.Right=D\nkey.Start=Left");
        let mut arrows = MenuKeys::default();
        for (i, bound) in [Key::W, Key::S, Key::A, Key::D].into_iter().enumerate() {
            let arrow = KEYS[i + 4].0;
            let bit = 0x0800 >> i;
            for keys in [vec![bound], vec![arrow], vec![arrow, bound]] {
                assert_eq!(arrows.buttons(&b, true, |k| keys.contains(&k), 0), bit);
            }
        }
        assert_eq!(
            arrows.buttons(&b, true, |k| k == Key::Left, 1 << DEFAULT_PAD[0]),
            0x8200
        );
        assert_eq!(arrows.buttons(&b, false, |k| k == Key::Left, 0), 0);
        assert_eq!(arrows.buttons(&b, false, |_| false, 0), 0);
        assert_eq!(arrows.buttons(&b, false, |k| k == Key::Left, 0), 0x1000);
        // Binding S to Down swaps the original X action onto Down.
        assert_eq!(arrows.buttons(&b, false, |k| k == Key::Down, 0), 0x0040);
        assert_eq!(arrows.buttons(&b, false, |k| k == Key::S, 0), 0x0400);
    }
    #[test]
    fn enter_confirms_in_menus() {
        let start = Bindings::default();
        let mut back = start;
        back.bind_key(2, Key::Enter);
        let mut unbound = start;
        unbound.bind_key(3, Key::T);
        for (b, bound) in [(start, 0x1000), (back, 0x2000), (unbound, 0)] {
            let mut keys = MenuKeys::default();
            let mut press = |menu, down| keys.buttons(&b, menu, |k| down && k == Key::Enter, 0);
            // It opens a menu and is still held: nothing is confirmed.
            assert_eq!(press(false, true), bound);
            assert_eq!(press(true, true), bound);
            assert_eq!(press(true, false), 0);
            // Held from one menu to the next, it stays a single press.
            assert_eq!(press(true, true), 0x8000);
            assert_eq!(press(false, true), 0x8000);
            assert_eq!(press(true, true), 0x8000);
            assert_eq!(press(false, false), 0);
            assert_eq!(press(false, true), bound);
        }
        let mut keys = MenuKeys::default();
        assert_eq!(
            keys.buttons(&start, true, |k| k == Key::NumPadEnter, 0),
            0x8000
        );
    }
    #[test]
    fn layouts_switch_and_keep_custom() {
        let mut b = Bindings::default();
        let names = |b: &mut Bindings, forward| {
            b.switch_layout(forward);
            b.layout()
        };
        assert_eq!(names(&mut b, true), "WASD");
        assert_eq!(names(&mut b, true), "Arrow keys");
        assert_eq!(names(&mut b, false), "WASD");
        b.bind_key(0, Key::K);
        assert_eq!(b.layout(), "Custom");
        let custom = b.keys;
        assert_eq!(names(&mut b, true), "Arrow keys");
        // The own layout is still there after a restart.
        let mut text = String::new();
        b.write(&mut text);
        let mut b = Bindings::default();
        b.load(&text);
        assert_eq!(b.layout(), "Arrow keys");
        assert_eq!(names(&mut b, false), "Custom");
        assert_eq!(b.keys, custom);
        assert_eq!(names(&mut b, false), "WASD");
    }
    #[test]
    fn key_presets() {
        assert_eq!(KEY_PRESETS[0].1, KEYS.map(|(k, _)| k));
        for (name, layout) in KEY_PRESETS {
            for (i, key) in layout.iter().enumerate() {
                assert!(keys().contains(key), "{name}: {key:?} cannot be saved");
                assert!(!layout[..i].contains(key), "{name}: {key:?} is used twice");
            }
            let b = Bindings {
                keys: layout,
                ..Default::default()
            };
            let mut text = String::new();
            b.write(&mut text);
            let mut restored = Bindings::default();
            restored.load(&text);
            assert_eq!(b, restored);
        }
    }
    #[test]
    fn keyboard_and_controller() {
        assert_eq!(size_of::<State>(), 16);
        let mut b = Bindings::default();
        for (i, key) in KEYS.iter().enumerate() {
            assert_eq!(b.buttons(|k| k == key.0, 0), 0x8000 >> i);
            assert_eq!(b.buttons(|_| false, 1 << DEFAULT_PAD[i]), 0x8000 >> i);
        }
        let mut s = State {
            buttons: 0x1000,
            x: 15001,
            y: 20000,
            ..Default::default()
        };
        assert_eq!(b.buttons(|_| false, s.buttons()), 0x8900);
        s.x = 100;
        s.y = 0;
        s.right_trigger = 255;
        assign(&mut b.pad, 10, 11);
        assert_eq!(b.buttons(|_| false, s.buttons()), 0x8020);
        b.bind_key(0, Key::X);
        assert_eq!(b.buttons(|k| k == Key::Z, 0), 0x80);
        b.bind_key(3, Key::LeftShift);
        assert_eq!(b.buttons(|k| k == Key::LeftShift, 0), 0x1000);
        let mut cfg = String::new();
        b.write(&mut cfg);
        let mut restored = Bindings::default();
        restored.load(&cfg);
        assert_eq!(b, restored);
    }
    #[test]
    fn mouse_actions_and_menu_capture() {
        let mut b = Bindings::default();
        let mut mouse = Mouse {
            position: Some([10, 10]),
            ..Default::default()
        };
        for (i, expected) in [0x8000, 0x80, 0x40].into_iter().enumerate() {
            let buttons = [0, 1, 2].map(|n| n == i);
            assert_eq!(mouse.update(buttons, false, &b), expected);
            assert_eq!(mouse.pressed, Some(i));
            assert_eq!(mouse.update(buttons, true, &b), expected);
            assert_eq!(mouse.pressed, None);
            assert_eq!(mouse.update([false; 3], true, &b), 0);
        }
        assign(&mut b.mouse, 0, 1);
        assert_eq!(mouse.update([true, false, false], true, &b), 0x8000);
        mouse.update([false; 3], true, &b);
        assert_eq!(mouse.update([false, true, false], true, &b), 0x2000);
        assert_eq!(mouse.update([true, false, false], false, &b), 0x80);
        assert_eq!(mouse.update([false, true, false], false, &b), 0x8000);
        mouse.position = None;
        assert_eq!(mouse.update([false, false, true], true, &b), 0);
        assert_eq!(mouse.pressed, Some(2));
    }

    #[test]
    fn directions_walk_while_something_else_aims() {
        const UP: u16 = 0x800;
        let off = None;
        let on = Some([0, 0]);
        let mouse = |aims| Mouse {
            shape: crate::play::cursor::HAND,
            position: Some([10, 10]),
            active: aims,
            aims,
            free: true,
            ..Default::default()
        };
        // Keys walk with the mouse, and move the cursor without.
        for aims in [true, false] {
            let mut m = mouse(aims);
            m.share(UP, UP, 0, off);
            assert_eq!((m.walks, m.active), (aims, aims));
        }
        // Also when it is beside the picture.
        let mut m = mouse(true);
        (m.active, m.position) = (false, None);
        m.share(UP, UP, 0, off);
        assert!(m.walks);
        // A controller needs the setting.
        for (stick, walks) in [(off, false), (on, true)] {
            let mut m = mouse(false);
            m.share(UP, UP, UP, stick);
            assert_eq!(m.walks, walks);
        }
        // Nothing walks while the game waits for a choice.
        let mut m = mouse(true);
        m.free = false;
        m.share(UP, 0, UP, on);
        assert!(!m.walks && !m.active);
        // The stick takes over from the mouse.
        let mut m = mouse(true);
        m.share(0, 0, 0, Some([5, 0]));
        assert!(!m.active && m.stick == [5, 0]);
        // Clicking during a walk brings the cursor to the mouse.
        let mut m = mouse(false);
        m.shape = 0;
        m.update([true, false, false], false, &Bindings::default());
        m.share(UP, 0, 0, off);
        assert!(m.active && m.walks);
        m.share(UP, UP, 0, off);
        assert!(!m.active);
        // If the mouse always aims, keys never take that away.
        for (shape, free) in [(0, true), (crate::play::cursor::HAND, false)] {
            let mut m = mouse(true);
            (m.always, m.shape, m.free) = (true, shape, free);
            m.share(UP, UP, 0, off);
            assert!(m.always_out());
            m.share(UP, UP, UP, off);
            assert!(!m.always_out());
        }
        // Neither does it need the mouse with the right stick.
        let mut m = mouse(false);
        m.share(UP, UP, 0, on);
        assert!(m.always_out() && m.walks);
        m.leave();
        assert!(!m.always_out());
    }
    #[test]
    fn rumble_ends_and_the_stronger_wins() {
        let mut pads = Pads::default();
        assert_eq!(pads.strength(Instant::now()), [0; 2]);
        pads.rumble(Rumble::Hit);
        pads.rumble(Rumble::Shot);
        let now = Instant::now();
        assert_eq!(pads.strength(now), [0xc000, 0xa000]);
        let later = now + Duration::from_millis(150);
        assert_eq!(pads.strength(later), [0xc000, 0x6000]);
        assert_eq!(pads.strength(now + Duration::from_secs(1)), [0; 2]);
        pads.shake(true);
        assert_eq!(pads.motors, [0xc000, 0xa000]);
        pads.shake(false);
        assert_eq!(pads.motors, [0; 2]);
        assert_eq!(pads.strength(now), [0; 2]);
    }
    #[test]
    fn right_stick_speed() {
        assert_eq!(cursor_speed([0, 0]), [0, 0]);
        assert_eq!(cursor_speed([5000, -5000]), [0, 0]);
        assert_eq!(cursor_speed([32767, 0]), [1024, 0]);
        // Up on the stick is up on the screen.
        assert_eq!(cursor_speed([0, 32767]), [0, -1024]);
        let [x, y] = cursor_speed([i16::MIN; 2]);
        assert!(x == -y && (-725..-720).contains(&x));
        let [x, _] = cursor_speed([16000, 0]);
        assert!((1..256).contains(&x));
        assert_eq!(further([1, -9], [5, 5]), [1, -9]);
        assert_eq!(further([0, 0], [i16::MIN; 2]), [i16::MIN; 2]);
    }

    #[test]
    fn pointer_tracks_content() {
        assert_eq!(
            position((1600, 900), (800., 450.), true, false),
            Some([128, 112])
        );
        assert_eq!(position((1600, 900), (287., 450.), true, false), None);
        assert_eq!(
            position((1600, 900), (288., 450.), true, false),
            Some([0, 112])
        );
        assert_eq!(position((1920, 1080), (10., 500.), false, false), None);
        assert_eq!(position((1024, 1024), (512., 63.), false, false), None);
        assert_eq!(
            position((1024, 1024), (512., 512.), false, false),
            Some([128, 112])
        );
        let m = Mouse {
            position: Some([128, 112]),
            active: true,
            shape: crate::play::cursor::WEAPON,
            ..Default::default()
        };
        assert_eq!(m.target(), Some((121 << 8, 106 << 8)));
        // Beside the screen, but only while the scene goes on there.
        for (x, column) in [(1., -72), (287., -1), (1599., 327)] {
            let at = |sides| position((1600, 900), (x, 450.), true, sides);
            assert_eq!((at(true), at(false)), (Some([column, 112]), None));
        }
        for (column, sides, x) in [(-72, true, -69), (327, true, 311), (327, false, 239)] {
            let m = Mouse {
                position: Some([column, 112]),
                active: true,
                sides,
                ..Default::default()
            };
            assert_eq!(m.target(), Some((x << 8, 112 << 8)));
        }
    }
}
