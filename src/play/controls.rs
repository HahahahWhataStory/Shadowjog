//! One tick of the player's input, and the services that open a choice for it.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::play::cursor;
use crate::scripts::dispatch::Service;
use crate::state::roster::{PLAYER, Stat};
use crate::state::tables::PHONE_LIST;
use crate::state::{Byte, Field, SCROLL};

const SPEED: [fn(u32) -> Field; 2] = [Field::SpeedX, Field::SpeedY];
const B: u16 = 0x8000;
const A: u16 = 0x80;
const X: u16 = 0x40;

impl Game<'_> {
    /// Returns the buttons that fire or cast.
    fn player_controls(&mut self) -> Result<u16> {
        let player = self.get(Field::Player(0));
        self.set(Field::Argument(0), player);
        let player = player as u32;
        self.drawing_time(300)?;
        let pressed = self.get(Field::Pressed(0));
        if pressed & 0x2000 != 0 {
            self.party_status()?
        } else if pressed & 0x1000 != 0 {
            self.pause(Service::OwnCharacterMenu)?
        } else if pressed & 0x4000 != 0 {
            self.pause(Service::Shortcut)?
        } else if self.get(Field::PointerShape(0)) != 0 {
            return self.use_cursor(player);
        } else if pressed & 0x80f0 == 0 {
            self.steer(player)?
        } else {
            if self.get(Field::Standing(0)) == 0 {
                self.set(Field::Standing(0), 0xffff);
                for p in SPEED {
                    self.set(p(player), 0)
                }
            }
            if pressed & A != 0 {
                self.draw_own_weapon(player)?
            } else if pressed & X != 0 {
                self.prepare_spell(player)?
            } else {
                self.reach(player)?
            }
        }
        Ok(0)
    }
    fn reach(&mut self, player: u32) -> Result {
        self.show_cursor(cursor::HAND, true)?;
        self.set_pose(player, 0)
    }
    fn draw_own_weapon(&mut self, player: u32) -> Result {
        if PLAYER.get(self, Stat::Weapon) >= 0x8000 {
            self.notice(18, 0x757c)?;
            return self.set_pose(player, 0);
        }
        self.show_cursor(cursor::WEAPON, true)?;
        let kind = PLAYER.get(self, Stat::Power);
        let pose = if kind < 7 { 4 } else { 7 };
        self.set(Field::WeaponPose(0), pose + 1);
        self.set(Field::AimingWeapon(0), 0xffff);
        self.set_pose(player, pose)
    }
    fn prepare_spell(&mut self, player: u32) -> Result {
        if self.get(Field::SpellScript(0)) == 0 {
            self.notice(15, 0x74b7)?;
            return self.set_pose(player, 0);
        }
        self.show_cursor(cursor::SPELL, true)?;
        self.set(Field::AimingSpell(0), 0xffff);
        self.set_pose(player, 3)
    }
    /// A line at the bottom of the screen until a button is pressed.
    fn notice(&mut self, width: u16, text: u16) -> Result {
        let window = self.window(2, 23, width, 3)?;
        self.label(text)?;
        self.dismiss()?;
        self.close_window(window)
    }
    /// Walk where the pad points, as turned by the settings.
    fn steer(&mut self, player: u32) -> Result {
        let pad = self.get(Field::Held(0)) >> 8 & 15;
        let mut way = self.rom.u16(Asset::PadDirections + 2 * pad as usize);
        if way < 16 {
            let turn = self.devices.save_byte(crate::state::save::SETTINGS + 1) as u16;
            way = way.wrapping_sub(2 * turn) & 14
        }
        for (p, table) in SPEED
            .into_iter()
            .zip([Asset::WalkSpeedX, Asset::WalkSpeedY])
        {
            let mut v = self.rom.u16(table + way as usize);
            if self.debug.fast {
                v = v.wrapping_mul(2)
            }
            self.set(p(player), v)
        }
        self.drawing_time(500)?;
        let standing = self.get(Field::Standing(0)) != 0;
        if way == 16 {
            if !standing {
                self.set_pose(player, 0)?;
                self.set(Field::Standing(0), 0xffff)
            }
            return Ok(());
        }
        if standing {
            self.set_pose(player, 2)?;
            self.set(Field::Standing(0), 0)
        }
        self.face(player, way / 2)
    }
    /// The cursor is out: turn towards it, and fire, cast or put it away.
    fn use_cursor(&mut self, player: u32) -> Result<u16> {
        let turned = self.face_cursor(player)?;
        let pressed = self.get(Field::Pressed(0));
        let casting = self.get(Field::AimingSpell(0)) != 0;
        if casting || self.get(Field::AimingWeapon(0)) != 0 {
            let held = self.get(Field::Held(0));
            if held & (A | X) != 0 {
                // Automatic weapons and one spell go on while A is held.
                let mut automatic = casting && self.get(Field::SpellScript(0)) == 0x1ec;
                if !automatic {
                    let target = self.get(Field::PointerTarget(0));
                    if self.get(Field::Focus(0)) >= 0x8000
                        || self.get(Field::Flags(target as u32)) < 0x8000
                    {
                        return Ok(pressed & A);
                    }
                    self.set(Field::Target(0), target);
                    automatic = PLAYER.get(self, Stat::Kind) == 1
                }
                return Ok(if automatic {
                    held & A | pressed & X
                } else {
                    pressed & (A | X)
                });
            }
        } else if pressed & (A | X) != 0 {
            self.hide_cursor()?;
            return Ok(0);
        } else if self.get(Field::Focus(0)) < 0x8000 {
            return Ok(0);
        }
        if pressed & (B | 0x30) != 0 {
            self.set(Field::AimingWeapon(0), 0);
            self.set(Field::AimingSpell(0), 0);
            // After a turn the original has lost the actor, and the pose stays.
            if !turned {
                self.set_pose(player, 0)?
            }
            self.hide_cursor()?
        }
        Ok(0)
    }
    /// True if the pose started again for a new direction.
    fn face_cursor(&mut self, player: u32) -> Result<bool> {
        let [x, y, z, depth] =
            [Field::X, Field::Y, Field::Z, Field::Depth].map(|p| self.get(p(player)));
        let [across, down] = SCROLL.map(|p| self.get(p));
        let cursor = [0, 2].map(|i| self.get(Field::PointerPosition(i)) >> 2);
        let dy = (0xbecu16.wrapping_sub(depth).wrapping_sub(z))
            .wrapping_sub(down)
            .wrapping_sub(0x41)
            .wrapping_shl(4)
            .wrapping_sub(cursor[1]) as i16;
        let dx = (0x5ecu16.wrapping_add(y).wrapping_sub(x))
            .wrapping_sub(across)
            .wrapping_shl(4)
            .wrapping_sub(cursor[0]) as i16;
        let (right, below) = (dx < 0, dy < 0);
        let (dx, dy) = (dx.unsigned_abs(), dy.unsigned_abs());
        let direction = if dy / 2 >= dx {
            if below { 5 } else { 1 }
        } else if dx / 2 >= dy {
            if right { 7 } else { 3 }
        } else {
            match (right, below) {
                (true, true) => 6,
                (true, false) => 0,
                (false, true) => 4,
                (false, false) => 2,
            }
        };
        self.drawing_time(900)?;
        self.turn_to(player, direction)
    }

    /// Zero without a choice.
    fn choose_phone_number(&mut self) -> Result<u16> {
        let mut numbers = vec![];
        loop {
            let number = self.get(Field::PhoneNumber(2 * numbers.len() as u32));
            if number == 0 || numbers.len() > 32 {
                break;
            }
            numbers.push(number)
        }
        if numbers.is_empty() {
            // The original closes a window here that it has not opened.
            let window = self.get(Field::Argument(14));
            self.close_window(window)?;
            return Ok(0);
        }
        let window = self.window(14, 5, 16, 7)?;
        PHONE_LIST.set_word(self, 0, 0x70c8);
        for (i, &number) in numbers.iter().enumerate() {
            let text = self.rom.u16(Asset::Messages + 2 * number as usize);
            PHONE_LIST.set_word(self, 2 + 2 * i as u32, text)
        }
        PHONE_LIST.set_word(self, 2 + 2 * numbers.len() as u32, 0);
        let choice = self.choose(window, PHONE_LIST, 5, None)?;
        self.close_window(window)?;
        Ok(match choice {
            0 | 0xffff => 0,
            n => numbers[n as usize - 1],
        })
    }
    /// The main loop starts the Matrix after this tick.
    pub(crate) fn enter_matrix(&mut self) -> Result {
        let [option, scene, x, y, decker] = [0, 2, 4, 6, 8].map(|p| self.get(Field::Argument(p)));
        self.set(Field::SceneRequest(0), 0xfffe);
        self.set(Field::Scene(0), scene);
        for (p, v) in [
            (Byte::DeckerStorage, 0x40),
            (Byte::MazeKind, y),
            (Byte::MazeNumber, option),
            (Byte::KnownNodes, x),
        ] {
            self.set_byte(p, v as u8)
        }
        self.drawing_time(1200)?;
        let member = self.member(decker);
        if member >= 0x8000 {
            return Ok(());
        }
        let sheet = self.member_sheet(member, 9);
        let skill = sheet.get(self, 0);
        self.set_byte(Byte::DeckerSkill, skill);
        // The party has the same size as the table at most.
        let Some(place) = (0..=member)
            .rev()
            .step_by(2)
            .find(|&i| self.get(Field::MemberObject(i)) == decker)
        else {
            return Ok(());
        };
        let actor = self.get(Field::PartyActor(place)) as u32;
        let state = self.actor_record(actor);
        if state.present() {
            let health = state.quantity(self);
            self.set_byte(Byte::DeckerHealth, health);
            self.set(Field::MatrixRecord(0), state.0)
        }
        Ok(())
    }
    /// A companion's spell, chosen by the player.
    fn choose_and_cast(&mut self, actor: u32) -> Result {
        self.set(Field::MenuOpen(0), 0xffff);
        let object = self.get(Field::Item(actor));
        let member = self.member(object);
        self.set(Field::MenuObject(0), object);
        self.set(Field::MenuActor(0), actor as u16);
        self.set(Field::MenuMember(0), member as u16);
        let sheet = self.member_sheet(member, 6);
        self.show_sheet(sheet);
        self.set(Field::CloseMenus(0), 0);
        self.magic(true)?;
        self.set(Field::MenuOpen(0), 0);
        Ok(())
    }

    pub(crate) fn control_service(&mut self, entry: Service, a: u32) -> Result<bool> {
        let result = match entry {
            Service::PlayerControls => Some(self.player_controls()?),
            Service::ChoosePhoneNumber => Some(self.choose_phone_number()?),
            Service::EnterMatrix => {
                self.enter_matrix()?;
                None
            }
            Service::ChooseAndCast => {
                self.choose_and_cast(a)?;
                None
            }
            Service::DebugBreak => {
                return Err(format!("a script stopped with debug_break({a:#06x})"));
            }
            _ => return Ok(false),
        };
        if let Some(value) = result {
            self.set(Field::Argument(0), value)
        }
        Ok(true)
    }
}
