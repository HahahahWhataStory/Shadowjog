//! SDL owns the game window and dispatches input on the game thread.
//! The editors keep their independent minifb windows.
use super::input::{self, State};
use minifb::{Key, MouseButton};
use sdl2::{
    controller::{Axis, Button, GameController},
    event::{Event, WindowEvent},
    keyboard::Scancode,
    pixels::PixelFormatEnum,
    rect::Rect,
    surface::Surface,
    video::FullscreenType,
};

pub(crate) struct Window {
    pub native: sdl2::video::Window,
    events: sdl2::EventPump,
    sdl: sdl2::Sdl,
    controllers: Option<sdl2::GameControllerSubsystem>,
    open: bool,
    editor_pressed: bool,
}

impl Window {
    pub fn new(title: &str) -> Result<Self, String> {
        let sdl = sdl2::init()?;
        let video = sdl.video()?;
        println!("Window: {}", video.current_video_driver());
        let scale = video.display_usable_bounds(0).map_or(3, |r| {
            (r.width() / 256)
                .min(r.height().saturating_sub(64) / 224)
                .clamp(1, 4)
        });
        let native = video
            .window(title, 256 * scale, 224 * scale)
            .position_centered()
            .resizable()
            .build()
            .map_err(|e| e.to_string())?;
        let controllers = sdl
            .game_controller()
            .map_err(|e| eprintln!("Controllers unavailable: {e}"))
            .ok();
        Ok(Self {
            native,
            events: sdl.event_pump()?,
            sdl,
            controllers,
            open: true,
            editor_pressed: false,
        })
    }

    pub fn update(&mut self) {
        self.editor_pressed = false;
        for event in self.events.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::Window {
                    win_event: WindowEvent::Close,
                    ..
                } => self.open = false,
                Event::KeyDown {
                    scancode: Some(Scancode::F8),
                    repeat: false,
                    ..
                } => self.editor_pressed = true,
                _ => {}
            }
        }
    }

    pub fn draw(&mut self, pixels: &mut [u32]) -> Result<(), String> {
        self.update();
        let mut screen = self.native.surface(&self.events)?;
        let (w, h) = screen.size();
        if w == 0 || h == 0 {
            return Ok(());
        }
        let scale = (w as f64 / 512.).min(h as f64 / 448.);
        let (width, height) = ((512. * scale).round() as u32, (448. * scale).round() as u32);
        let dest = Rect::new(
            ((w - width) / 2) as i32,
            ((h - height) / 2) as i32,
            width,
            height,
        );
        let image = Surface::from_data(
            bytemuck::cast_slice_mut(pixels),
            512,
            448,
            512 * 4,
            PixelFormatEnum::RGB888,
        )?;
        screen.fill_rect(None, sdl2::pixels::Color::BLACK)?;
        image.blit_scaled(None, &mut screen, dest)?;
        screen.update_window()
    }

    pub fn fullscreen(&mut self, on: bool) -> Result<(), String> {
        self.native.set_fullscreen(if on {
            FullscreenType::Desktop
        } else {
            FullscreenType::Off
        })
    }
    pub fn is_fullscreen(&self) -> bool {
        self.native.fullscreen_state() != FullscreenType::Off
    }
    pub fn set_title(&mut self, title: &str) {
        let _ = self.native.set_title(title);
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn is_active(&self) -> bool {
        self.native.has_input_focus()
    }
    pub fn get_size(&self) -> (usize, usize) {
        let (w, h) = self.native.size();
        (w as usize, h as usize)
    }
    pub fn set_cursor_visibility(&self, visible: bool) {
        self.sdl.mouse().show_cursor(visible);
    }
    pub fn pointer(&self) -> input::Pointer {
        let mouse = self.events.mouse_state();
        (
            self.get_size(),
            self.native
                .has_mouse_focus()
                .then_some((mouse.x() as f32, mouse.y() as f32)),
        )
    }
    pub fn get_mouse_down(&self, button: MouseButton) -> bool {
        let m = self.events.mouse_state();
        match button {
            MouseButton::Left => m.left(),
            MouseButton::Right => m.right(),
            MouseButton::Middle => m.middle(),
        }
    }
    pub fn editor_pressed(&self) -> bool {
        self.editor_pressed && self.is_active()
    }
    pub fn is_key_down(&self, key: Key) -> bool {
        self.is_active()
            && scan(key).is_some_and(|s| self.events.keyboard_state().is_scancode_pressed(s))
    }
    pub fn get_keys(&self) -> Vec<Key> {
        input::keys()
            .iter()
            .copied()
            .filter(|&k| self.is_key_down(k))
            .collect()
    }
    pub fn scan_pads(&self, pads: &mut Vec<GameController>) {
        pads.retain(GameController::attached);
        let Some(api) = &self.controllers else { return };
        for index in 0..api.num_joysticks().unwrap_or(0) {
            if pads.len() == 4 {
                break;
            }
            if api.is_game_controller(index)
                && let Ok(pad) = api.open(index)
                && !pads.iter().any(|p| p.instance_id() == pad.instance_id())
            {
                pads.push(pad);
            }
        }
    }
}

pub(super) fn read(pad: &GameController) -> Option<State> {
    if !pad.attached() {
        return None;
    }
    Some(pad_state(|b| pad.button(b), |a| pad.axis(a)))
}

fn pad_state(button: impl Fn(Button) -> bool, axis: impl Fn(Axis) -> i16) -> State {
    use Button::*;
    let mut buttons = 0;
    for (bit, b) in [
        DPadUp,
        DPadDown,
        DPadLeft,
        DPadRight,
        Start,
        Back,
        LeftStick,
        RightStick,
        LeftShoulder,
        RightShoulder,
        A,
        B,
        X,
        Y,
    ]
    .into_iter()
    .enumerate()
    {
        if button(b) {
            buttons |= 1 << if bit < 10 { bit } else { bit + 2 };
        }
    }
    State {
        buttons,
        x: axis(Axis::LeftX),
        y: axis(Axis::LeftY).saturating_neg(),
        right_x: axis(Axis::RightX),
        right_y: axis(Axis::RightY).saturating_neg(),
        left_trigger: (axis(Axis::TriggerLeft).max(0) >> 7) as u8,
        right_trigger: (axis(Axis::TriggerRight).max(0) >> 7) as u8,
        ..Default::default()
    }
}

// Use physical keys so the saved bindings remain independent of text input.
fn scan(key: Key) -> Option<Scancode> {
    use Scancode as S;
    Some(match key {
        Key::Key0 => S::Num0,
        Key::Key1 => S::Num1,
        Key::Key2 => S::Num2,
        Key::Key3 => S::Num3,
        Key::Key4 => S::Num4,
        Key::Key5 => S::Num5,
        Key::Key6 => S::Num6,
        Key::Key7 => S::Num7,
        Key::Key8 => S::Num8,
        Key::Key9 => S::Num9,
        Key::A => S::A,
        Key::B => S::B,
        Key::C => S::C,
        Key::D => S::D,
        Key::E => S::E,
        Key::F => S::F,
        Key::G => S::G,
        Key::H => S::H,
        Key::I => S::I,
        Key::J => S::J,
        Key::K => S::K,
        Key::L => S::L,
        Key::M => S::M,
        Key::N => S::N,
        Key::O => S::O,
        Key::P => S::P,
        Key::Q => S::Q,
        Key::R => S::R,
        Key::S => S::S,
        Key::T => S::T,
        Key::U => S::U,
        Key::V => S::V,
        Key::W => S::W,
        Key::X => S::X,
        Key::Y => S::Y,
        Key::Z => S::Z,
        Key::F4 => S::F4,
        Key::F5 => S::F5,
        Key::F6 => S::F6,
        Key::F7 => S::F7,
        Key::F9 => S::F9,
        Key::F10 => S::F10,
        Key::F12 => S::F12,
        Key::Down => S::Down,
        Key::Left => S::Left,
        Key::Right => S::Right,
        Key::Up => S::Up,
        Key::Apostrophe => S::Apostrophe,
        Key::Backquote => S::Grave,
        Key::Backslash => S::Backslash,
        Key::Comma => S::Comma,
        Key::Equal => S::Equals,
        Key::LeftBracket => S::LeftBracket,
        Key::Minus => S::Minus,
        Key::Period => S::Period,
        Key::RightBracket => S::RightBracket,
        Key::Semicolon => S::Semicolon,
        Key::Slash => S::Slash,
        Key::Backspace => S::Backspace,
        Key::Delete => S::Delete,
        Key::End => S::End,
        Key::Enter => S::Return,
        Key::Home => S::Home,
        Key::Insert => S::Insert,
        Key::PageDown => S::PageDown,
        Key::PageUp => S::PageUp,
        Key::Space => S::Space,
        Key::LeftShift => S::LShift,
        Key::RightShift => S::RShift,
        Key::LeftCtrl => S::LCtrl,
        Key::RightCtrl => S::RCtrl,
        Key::LeftAlt => S::LAlt,
        Key::RightAlt => S::RAlt,
        Key::NumPad0 => S::Kp0,
        Key::NumPad1 => S::Kp1,
        Key::NumPad2 => S::Kp2,
        Key::NumPad3 => S::Kp3,
        Key::NumPad4 => S::Kp4,
        Key::NumPad5 => S::Kp5,
        Key::NumPad6 => S::Kp6,
        Key::NumPad7 => S::Kp7,
        Key::NumPad8 => S::Kp8,
        Key::NumPad9 => S::Kp9,
        Key::NumPadDot => S::KpPeriod,
        Key::NumPadSlash => S::KpDivide,
        Key::NumPadAsterisk => S::KpMultiply,
        Key::NumPadMinus => S::KpMinus,
        Key::NumPadPlus => S::KpPlus,
        Key::NumPadEnter => S::KpEnter,
        Key::F1 => S::F1,
        Key::F2 => S::F2,
        Key::F3 => S::F3,
        Key::F8 => S::F8,
        Key::Escape => S::Escape,
        Key::Tab => S::Tab,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fullscreen_modifiers() {
        assert_eq!(scan(Key::LeftAlt), Some(Scancode::LAlt));
        assert_eq!(scan(Key::RightAlt), Some(Scancode::RAlt));
    }

    #[test]
    fn all_bindings_have_distinct_scancodes() {
        let mut seen = std::collections::HashSet::new();
        for &key in input::keys() {
            assert!(seen.insert(scan(key).unwrap()));
        }
    }
    #[test]
    fn pad_axes_and_buttons() {
        let state = pad_state(
            |b| matches!(b, Button::Start | Button::A | Button::RightShoulder),
            |a| match a {
                Axis::LeftY | Axis::RightY => i16::MIN,
                Axis::TriggerLeft => i16::MAX,
                _ => 0,
            },
        );
        assert_eq!(state.buttons(), 0x1611);
        assert_eq!(state.right_y, i16::MAX);
    }
}
