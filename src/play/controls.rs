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
        self.keep_hand_out(player)?;
        if pressed & 0x2000 != 0 {
            self.party_status()?
        } else if pressed & 0x1000 != 0 {
            self.pause(Service::OwnCharacterMenu)?
        } else if pressed & 0x4000 != 0 {
            self.pause(Service::Shortcut)?
        } else if self.host.mouse.roams && pressed & (A | X) == 0 {
            // Using what the hand points at is up to interact().
            self.steer(player)?
        } else if self.get(Field::PointerShape(0)) != 0 && !self.host.mouse.roams {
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
            if self.host.mouse.roams {
                self.hide_cursor()?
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
    /// While the mouse or the right stick aims, the hand is out whenever no
    /// weapon or spell is. The player walks and turns as without it.
    fn keep_hand_out(&mut self, player: u32) -> Result {
        let wanted = self.host.mouse.always_out();
        if !wanted {
            if self.host.mouse.roams {
                self.hide_cursor()?
            }
            return Ok(());
        }
        if self.get(Field::PointerShape(0)) != 0 {
            return Ok(());
        }
        // A menu or a conversation has taken the weapon's cursor away.
        if self.get(Field::AimingWeapon(0)) | self.get(Field::AimingSpell(0)) != 0 {
            self.set(Field::AimingWeapon(0), 0);
            self.set(Field::AimingSpell(0), 0);
            self.set_pose(player, 0)?
        }
        self.show_cursor(cursor::HAND, true)?;
        self.host.mouse.roams = true;
        Ok(())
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
        if self.walks_with_cursor() {
            self.steer(player)?;
            return Ok(0);
        }
        let walked = self.stop_to_aim(player)?;
        // Turning after a walk starts the pose again, but loses no actor.
        let turned = self.face_cursor(player)? && !walked;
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
            self.hide_cursor()?;
            self.keep_hand_out(player)?
        }
        Ok(0)
    }
    /// Whether the directions walk although the cursor is out, as something else
    /// moves it. Any other button stops the player, and so does going on firing.
    fn walks_with_cursor(&mut self) -> bool {
        let held = self.get(Field::Held(0));
        let pressed = self.get(Field::Pressed(0));
        if !self.host.mouse.walks || held & 0xf00 == 0 || pressed & (B | A | X | 0x30) != 0 {
            return false;
        }
        let casting = self.get(Field::AimingSpell(0)) != 0;
        let firing = held & A != 0
            && if casting && self.get(Field::SpellScript(0)) == 0x1ec {
                true
            } else {
                (casting || self.get(Field::AimingWeapon(0)) != 0)
                    && self.get(Field::Focus(0)) < 0x8000
                    && PLAYER.get(self, Stat::Kind) == 1
            };
        !firing
    }
    /// End a walk with the cursor out. True if there was one.
    fn stop_to_aim(&mut self, player: u32) -> Result<bool> {
        if self.get(Field::Standing(0)) != 0 {
            return Ok(false);
        }
        self.set(Field::Standing(0), 0xffff);
        for p in SPEED {
            self.set(p(player), 0)
        }
        let pose = if self.get(Field::AimingWeapon(0)) != 0 {
            self.get(Field::WeaponPose(0)).wrapping_sub(1)
        } else if self.get(Field::AimingSpell(0)) != 0 {
            3
        } else {
            0
        };
        self.set_pose(player, pose)?;
        Ok(true)
    }
    /// True if the pose started again for a new direction.
    pub(crate) fn face_cursor(&mut self, player: u32) -> Result<bool> {
        let [x, y, z, depth] =
            [Field::X, Field::Y, Field::Z, Field::Depth].map(|p| self.get(p(player)));
        let [across, down] = SCROLL.map(|p| self.get(p));
        let cursor = [
            (self.pointer_x() >> 2) as u16,
            self.get(Field::PointerPosition(2)) >> 2,
        ];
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::host::input::Rumble;
    use crate::state::POSITION;
    const RIGHT: u16 = 0x100;
    const LEFT: u16 = 0x200;

    /// Hold these buttons for some frames.
    fn hold(g: &mut Game, buttons: u16, frames: usize) {
        let now = g.host.time();
        let events = now..now + frames;
        g.host.events = events.map(|at| (at, buttons)).collect();
        while g.host.time() < now + frames {
            g.tick().unwrap();
        }
    }
    fn place(g: &mut Game) -> [u16; 2] {
        let player = g.get(Field::Player(0)) as u32;
        [0, 1].map(|i| g.get(POSITION[i](player)))
    }
    fn pointer(g: &mut Game) -> [u16; 2] {
        [0, 2].map(|i| g.get(Field::PointerPosition(i)))
    }
    fn pose(g: &mut Game) -> u16 {
        let player = g.get(Field::Player(0)) as u32;
        g.get(Field::Pose(player)) & 0x7fff
    }

    fn facing(g: &mut Game) -> u16 {
        let player = g.get(Field::Player(0)) as u32;
        g.get(Field::Facing(player))
    }
    /// Jake in the Grim Reaper Club.
    pub(crate) fn club() -> Game<'static> {
        let mut g = crate::test_game(usize::MAX);
        g.scripts = Some(crate::test_scripts());
        g.host.settings.instant_text = true;
        g.devices.enable_fast_assets();
        g.devices.frame_events(false, true);
        g.boot_spc().unwrap();
        g.begin(crate::story::title::Choice::New).unwrap();
        g.load_scene(5).unwrap();
        // Jake wakes up in the first scene, which is left out here.
        for (i, v) in [11, 358, 501, 64, 6, 0x8b2, 50].into_iter().enumerate() {
            g.set(Field::Argument(2 * i as u32), v)
        }
        g.join_party().unwrap();
        hold(&mut g, 0, 200);
        g
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn hand_stays_out() {
        let mut g = club();
        PLAYER.set(&mut g, Stat::Weapon, 0);
        PLAYER.set(&mut g, Stat::Power, 1);
        let ticks = |g: &mut Game| {
            let end = g.host.time() + 200;
            let mut n = 0;
            while g.host.time() < end {
                g.tick().unwrap();
                n += 1
            }
            n
        };
        let without = ticks(&mut g);
        assert_eq!(g.get(Field::PointerShape(0)), 0);
        let mouse = &mut g.host.mouse;
        (mouse.stick_on, mouse.walks) = (true, true);
        let with = ticks(&mut g);
        println!("{without} ticks without the hand, {with} with it");
        assert!(with * 100 >= without * 97);
        assert_eq!(g.get(Field::PointerShape(0)), cursor::HAND);

        // Walking neither moves it nor turns Jake towards it.
        g.host.mouse.stick = [-1024, -1024];
        hold(&mut g, 0, 90);
        g.host.mouse.stick = [0, 0];
        let corner = pointer(&mut g);
        for direction in [LEFT, RIGHT] {
            let before = place(&mut g);
            hold(&mut g, direction, 20);
            assert_ne!(place(&mut g), before);
            assert_eq!(pose(&mut g), 2);
            let before = facing(&mut g);
            hold(&mut g, 0, 20);
            assert_eq!(pose(&mut g), 0);
            assert_eq!(facing(&mut g), before);
            assert_eq!(pointer(&mut g), corner);
        }
        // Pressing B or L over nothing changes nothing.
        for button in [B, 0x20] {
            hold(&mut g, button, 4);
            hold(&mut g, 0, 10);
            assert!(g.host.mouse.roams);
            assert_eq!((pointer(&mut g), pose(&mut g)), (corner, 0));
        }
        // One press draws the weapon where the hand was, another brings it back.
        for (button, shape, aiming) in [(A, cursor::WEAPON, 4), (B, cursor::HAND, 0)] {
            hold(&mut g, button, 4);
            hold(&mut g, 0, 10);
            assert_eq!(g.get(Field::PointerShape(0)), shape);
            assert_eq!((pointer(&mut g), pose(&mut g)), (corner, aiming));
        }
        assert_eq!(g.get(Field::AimingWeapon(0)), 0);
        // Party status takes the hand away for a while.
        hold(&mut g, A, 4);
        hold(&mut g, 0, 10);
        let now = g.host.time();
        g.host.events = [(now, 0x2000), (now + 90, B), (now + 91, B)].into();
        while g.host.time() < now + 150 {
            g.tick().unwrap();
        }
        assert!(g.host.mouse.roams && g.get(Field::AimingWeapon(0)) == 0);
        assert_eq!((pointer(&mut g), pose(&mut g)), (corner, 0));
        // One press opens the menu of what it points at.
        let patron = (0..88)
            .step_by(2)
            .find(|&a| g.get(Field::Kind(a)) < 0x8000 && g.get(Field::Item(a)) == 0x185d)
            .unwrap();
        let player = g.get(Field::Player(0)) as u32;
        for (p, apart) in POSITION.into_iter().zip([0, 100, 0]) {
            let v = g.get(p(patron));
            g.set(p(player), v + apart)
        }
        hold(&mut g, 0, 100);
        let found = (3..206).step_by(4).any(|y| {
            (3..239).step_by(4).any(|x| {
                g.set(Field::PointerPosition(0), x << 8);
                g.set(Field::PointerPosition(2), y << 8);
                g.point().unwrap();
                g.get(Field::PointerTarget(0)) == patron as u16
            })
        });
        assert!(found);
        g.set(Field::VerbLabel(0), 0);
        let now = g.host.time();
        g.host.events = [(now + 2, B), (now + 60, 0x2000), (now + 61, 0x2000)].into();
        while g.host.time() < now + 100 {
            g.tick().unwrap();
        }
        assert_eq!(g.get(Field::VerbLabel(0)), 0x70c8);
        assert!(g.host.mouse.roams);
        // Without a stick or mouse it goes.
        g.host.mouse.stick_on = false;
        hold(&mut g, 0, 10);
        assert_eq!(g.get(Field::PointerShape(0)), 0);
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn fights_reach_the_sides() {
        const ON_SCREEN: u16 = 4;
        const SHOT_AT: u16 = 16;
        let mut g = club();
        g.host.use_card("sharp").unwrap();
        let mut settings = g.host.settings;
        PLAYER.set(&mut g, Stat::Weapon, 0);
        PLAYER.set(&mut g, Stat::Power, 1);
        g.host.mouse.stick_on = true;
        let column = |g: &mut Game, a: u32| {
            let [x, y, scroll] = [Field::X(a), Field::Y(a), SCROLL[0]].map(|p| g.get(p) as i32);
            (0x600 + y - x - scroll) >> 2
        };
        let player = g.get(Field::Player(0)) as u32;
        let patron = (0..88)
            .step_by(2)
            .find(|&a| g.get(Field::Kind(a)) < 0x8000 && g.get(Field::Item(a)) == 0x185d)
            .unwrap();
        for (target, push, end) in [(-40, -1024, -69), (295, 1024, 311)] {
            // Put someone on Jake's row, beside the original's screen.
            let apart = 2 * (target - column(&mut g, player)) as i16;
            let [x, y, z] = POSITION.map(|p| g.get(p(player)));
            let at = [
                x.wrapping_add_signed(-apart),
                y.wrapping_add_signed(apart),
                z,
            ];
            for wide in [false, true] {
                settings.wide = wide;
                g.host.set(settings).unwrap();
                for (p, v) in POSITION.into_iter().zip(at) {
                    g.set(p(patron), v)
                }
                hold(&mut g, 0, 10);
                assert_eq!(g.host.mouse.sides, wide);
                assert!((column(&mut g, patron) - target).abs() < 4);
                // Whether enemies there can shoot.
                assert_eq!(g.get(Field::Flags(patron)) & ON_SCREEN != 0, wide);
                g.host.mouse.stick = [push, 0];
                hold(&mut g, 0, 120);
                g.host.mouse.stick = [0, 0];
                let x = g.pointer_x() >> 8;
                assert_eq!(x, if wide { end } else { end.clamp(3, 239) });
            }
            hold(&mut g, A, 4);
            hold(&mut g, 0, 10);
            let found = (3..206).step_by(4).any(|y| {
                (target - 24..target + 24).step_by(4).any(|x| {
                    g.set_pointer_x(x << 8);
                    g.set(Field::PointerPosition(2), y << 8);
                    g.point().unwrap();
                    g.get(Field::PointerTarget(0)) == patron as u16
                })
            });
            assert!(found);
            hold(&mut g, 0, 4);
            // The cursor is drawn there, and stays on its target.
            let drawn = g.devices.picture().sprites[0].x;
            assert_eq!(drawn, g.pointer_x() >> 8);
            assert!((drawn - target).abs() < 30);
            assert_eq!(g.get(Field::PointerTarget(0)), patron as u16);
            // A shot counts, and Jake faces that way.
            let flags = g.get(Field::Flags(patron));
            g.set(Field::Flags(patron), flags & !SHOT_AT);
            assert!(g.sight(player, patron).unwrap().is_some());
            // A pistol, which the player feels.
            PLAYER.set(&mut g, Stat::Kind, 0);
            g.host.felt.clear();
            hold(&mut g, A, 4);
            hold(&mut g, 0, 20);
            assert_eq!(g.host.felt, [Rumble::Shot]);
            assert_ne!(g.get(Field::Flags(patron)) & SHOT_AT, 0);
            assert_eq!(facing(&mut g), if push < 0 { 3 } else { 7 });
            // The next press only counts once the shot is over.
            hold(&mut g, 0, 100);
            hold(&mut g, B, 4);
            hold(&mut g, 0, 10);
            assert!(g.host.mouse.roams);
        }
    }
    #[test]
    #[ignore = "needs ROM assets"]
    fn walk_while_aiming() {
        let mut g = club();
        for (button, aiming) in [(B, 0), (A, 4)] {
            if button == A {
                // Any pistol will do.
                PLAYER.set(&mut g, Stat::Weapon, 0);
                PLAYER.set(&mut g, Stat::Power, 1);
            }
            hold(&mut g, button, 4);
            hold(&mut g, 0, 10);
            assert_ne!(g.get(Field::PointerShape(0)), 0);
            assert_eq!(pose(&mut g), aiming);

            // As in the original, directions move the cursor.
            g.host.mouse.walks = false;
            let before = (place(&mut g), pointer(&mut g));
            hold(&mut g, LEFT, 20);
            assert_eq!(place(&mut g), before.0);
            assert_ne!(pointer(&mut g), before.1);
            hold(&mut g, 0, 10);

            // Now they walk, and the stick moves the cursor.
            g.host.mouse.walks = true;
            for direction in [LEFT, RIGHT] {
                g.host.mouse.stick = [0, -256];
                let before = (place(&mut g), pointer(&mut g));
                hold(&mut g, direction, 20);
                assert_ne!(place(&mut g), before.0);
                let now = pointer(&mut g);
                assert!(now[0] == before.1[0] && now[1] < before.1[1]);
                assert_eq!(pose(&mut g), 2);
                assert_ne!(g.get(Field::PointerShape(0)), 0);
            }
            g.host.mouse.stick = [0, 0];

            // Letting go brings the pose back, and Jake stands.
            hold(&mut g, 0, 10);
            assert_eq!(pose(&mut g), aiming);
            let before = place(&mut g);
            hold(&mut g, 0, 20);
            assert_eq!(place(&mut g), before);

            if aiming != 0 {
                // A shot stops the walk, which then goes on.
                hold(&mut g, LEFT, 10);
                hold(&mut g, LEFT | A, 4);
                let before = place(&mut g);
                hold(&mut g, LEFT, 10);
                assert_eq!(place(&mut g), before);
                assert_ne!(pose(&mut g), 2);
                hold(&mut g, RIGHT, 60);
                assert_ne!(place(&mut g), before);
                assert_eq!(pose(&mut g), 2);
            }

            // Putting it away during a walk leaves no pose behind.
            hold(&mut g, LEFT, 10);
            hold(&mut g, LEFT | 0x20, 4);
            hold(&mut g, 0, 10);
            assert_eq!(g.get(Field::PointerShape(0)), 0);
            assert_eq!(g.get(Field::AimingWeapon(0)), 0);
            assert_eq!(pose(&mut g), 0);
        }
    }
}
