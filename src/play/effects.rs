//! Effects that run beside the scripts: timed messages, the countdown, the
//! shaking player, tinted scenes and color cycling.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::devices::settings::Setting::*;
use crate::scripts::dispatch::Service;
use crate::state::{Field, SPEED};

const NONE: u16 = 0xffff;

impl Game<'_> {
    /// Open a window with one of the short messages. The message
    /// with the least time left makes room if there are four.
    pub(crate) fn message(&mut self) -> Result<u16> {
        if self.get(Field::Argument(8)) == 0x400 {
            self.set(Field::ShakeTime(0), 30)
        }
        self.window_call(Service::OpenWindow)?;
        let id = self.get(Field::Argument(0));
        let text = self.get(Field::Argument(10)).wrapping_mul(2);
        let text = self.data16(Asset::Messages + text as u32);
        self.label(text)?;
        let mut slot = 0;
        let mut least = NONE;
        let mut free = false;
        for i in [6, 4, 2, 0] {
            if self.get(Field::MessageWindow(i)) >= 0x8000 {
                slot = i;
                free = true;
                break;
            }
            let time = self.get(Field::MessageTime(i));
            if time <= least {
                least = time;
                slot = i
            }
        }
        if !free {
            let old = self.get(Field::MessageWindow(slot));
            self.close_window(old)?
        }
        let time = self.get(Field::Argument(12));
        self.set(Field::MessageTime(slot), time);
        self.set(Field::MessageWindow(slot), id);
        self.drawing_time(500)?;
        Ok(id)
    }
    pub(crate) fn close_messages(&mut self) -> Result {
        for i in [6, 4, 2, 0] {
            let id = self.get(Field::MessageWindow(i));
            if id < 0x8000 {
                self.close_window(id)?;
                self.set(Field::MessageWindow(i), NONE)
            }
        }
        self.set(Field::FirstWindow(0), 0);
        self.drawing_time(300)
    }
    pub(crate) fn countdown(&mut self) -> Result {
        let seconds = self.get(Field::CountdownSeconds(0));
        let frames = self.get(Field::CountdownFrames(0));
        if seconds >= 0x8000 || seconds | frames == 0 {
            return self.drawing_time(120);
        }
        if frames == 0 {
            self.set(Field::CountdownFrames(0), 0xdd4);
            for (i, v) in [8, 2, 17, 4, 0, 4, 180].into_iter().enumerate() {
                self.set(Field::Argument(2 * i as u32), v)
            }
            let id = self.message()?;
            self.position(id, 0, 0);
            self.set(Field::CountdownSeconds(0), seconds.wrapping_sub(1));
            self.number(seconds)?;
            let last = self.get(Field::CountdownSeconds(0)) == 0;
            return self.label(if last { 0x7484 } else { 0x746d });
        }
        let frames = frames - 1;
        self.set(Field::CountdownFrames(0), frames);
        // The beep doubles its rate near the end.
        let every = if self.get(Field::CountdownSeconds(0)) == 0 && frames < 0xe10 {
            0x1f
        } else {
            0x3f
        };
        if frames & every != 0 {
            return self.drawing_time(200);
        }
        self.sound_effect(0x26, 0xff, NONE, 7)
    }
    /// Push the player back and forth.
    pub(crate) fn quake(&mut self) -> Result {
        let player = self.get(Field::Player(0));
        let left = self.get(Field::HitTicks(0));
        if player < 0x8000 && left != 0 {
            let left = left - 1;
            self.set(Field::HitTicks(0), left);
            let speed = match left {
                0 => [0, 0],
                n if n & 1 != 0 => [0xfffc, 4],
                _ => [4, 0xfffc],
            };
            for (p, v) in SPEED.into_iter().zip(speed) {
                self.set(p(player as u32), v)
            }
        }
        self.drawing_time(110)
    }
    /// Change the brightness by a step every frame.
    pub(crate) fn start_fade(&mut self, step: u16) {
        self.set(Field::FadeStep(0), step);
        self.set(
            Field::FadeWait(0),
            (step as i16).unsigned_abs().wrapping_add(8),
        )
    }
    /// Turn the picture off from the next frame on.
    pub(crate) fn blank(&mut self) -> Result {
        self.set(Field::FadeStep(0), 0);
        self.set(Field::Brightness(0), 0x80);
        self.next_vblank()
    }
    pub(crate) fn plain_colors(&mut self) {
        self.color_math(&[0xe0], 0)
    }
    pub(crate) fn reset_tint(&mut self) {
        self.set(Field::ScreenEffect(0), 0);
        self.set(Field::TintPhase(0), 0x180);
        self.color_math(&[0xe0], 0)
    }
    fn color_math(&mut self, colors: &[u8], mode: u8) {
        for &c in colors {
            self.devices.set(BlendColor, c.into())
        }
        self.devices.set(BlendMode, mode.into())
    }
    /// A red flash, a white pulse or a slow red glow.
    pub(crate) fn tint(&mut self) -> Result {
        let kind = self.get(Field::ScreenEffect(0));
        let step = |g: &mut Self, by: u16, shift: u32| {
            let phase = g.get(Field::TintPhase(0)).wrapping_add(by) & 0x1ff;
            g.set(Field::TintPhase(0), phase);
            let level = g.data8(Asset::Sine + phase as u32) >> shift;
            (phase, level.saturating_sub(1))
        };
        if kind >= 0x8000 {
            self.set(Field::ScreenEffect(0), kind & 0x7ffc);
            self.color_math(&[0xe0], 0)
        } else if kind & 1 != 0 {
            self.color_math(&[0xe5], 0xe3);
            self.set(Field::ScreenEffect(0), kind & !1)
        } else if kind & 2 != 0 {
            let (phase, level) = step(self, 0x40, 3);
            self.color_math(&[level | 0xe0], 0x23);
            if phase == 0x180 {
                self.set(Field::ScreenEffect(0), kind & !2)
            }
        } else if kind & 4 != 0 {
            let (_, level) = step(self, 0x10, 4);
            self.color_math(&[level | 0x20, 0xc0], 0x23)
        }
        self.drawing_time(if kind == 0 { 90 } else { 400 })
    }
    /// Two color ranges step through pictures of their own.
    pub(crate) fn cycle_colors(&mut self) -> Result {
        for i in [0, 2] {
            let rate = self.get(Field::CycleRate(i));
            if rate == 0 {
                continue;
            }
            let time = self.get(Field::CycleTime(i)).wrapping_add(rate);
            self.set(
                Field::CycleTime(i),
                if time & 0x80 != 0 { time & 0x7f } else { time },
            );
            if time & 0x80 == 0 {
                continue;
            }
            let count = self.get(Field::CycleLength(i));
            let at = self.get(Field::CycleStep(i));
            let at = if self.get(Field::CycleColor(i)) >= 0x8000 {
                (if at == 0 { count } else { at }).wrapping_sub(1)
            } else if at.wrapping_add(1) == count {
                0
            } else {
                at.wrapping_add(1)
            };
            self.set(Field::CycleStep(i), at);
            let source = self.get(Field::CycleSource(i)).wrapping_add(at << 1);
            self.set(Field::CycleUpload(0), source.wrapping_add(at >> 15));
            self.set(Field::CycleIndex(0), i as u16);
            break;
        }
        self.drawing_time(300)
    }
}
