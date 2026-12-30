//! The pointer the player moves over a scene: its label, choosing actors and
//! places with it, and the menu of things to do with what it points at.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::devices::picture::{MARGIN, WIDTH};
use crate::interface::windows::{ListMode, Style, Words};
use crate::play::quick::{GIVE, QuickItem};
use crate::scripts::dispatch::Service;
use crate::state::tables::Source;
use crate::state::{Field, POSITION, SCROLL};

/// Cursor position in 1/256 pixels.
const POINTER: [Field; 2] = [Field::PointerPosition(0), Field::PointerPosition(2)];
/// Where on the actor the cursor points. It then follows the actor.
const GRIP: [Field; 2] = [Field::Grip(0), Field::Grip(2)];
const ORIGIN: [Field; 2] = [Field::PointerOrigin(0), Field::PointerOrigin(2)];
const NONE: u16 = 0xffff;
/// Actions there is room for.
const ROWS: usize = 11;

pub(crate) const HAND: u16 = 0xffff;
pub(crate) const WEAPON: u16 = 0xfffe;
pub(crate) const SPELL: u16 = 0xfffd;

/// Subtract in a chain, as SBC does when nothing sets carry in between.
struct Chain(u16, bool);
impl Chain {
    fn sub(self, v: u16) -> Self {
        let d = self.0 as i32 - v as i32 - i32::from(!self.1);
        Self(d as u16, d >= 0)
    }
}

impl Game<'_> {
    /// Column of the cursor in 1/256 pixels. In a wide picture it can lie
    /// beside the original's screen, and there is more than the game's word holds.
    pub(crate) fn pointer_x(&mut self) -> i32 {
        i32::from(self.get(POINTER[0])) + self.aside
    }
    pub(crate) fn set_pointer_x(&mut self, x: i32) {
        let inside = x.clamp(0, 0xffff);
        self.aside = x - inside;
        self.set(POINTER[0], inside as u16)
    }
    /// Change the shape, at the player if the cursor is to start there.
    /// One that is always out stays where it was.
    pub(crate) fn show_cursor(&mut self, shape: u16, start: bool) -> Result {
        let mouse = &mut self.host.mouse;
        let stays = mouse.placed && mouse.always_out();
        mouse.placed = true;
        mouse.roams = false;
        if start && !stays {
            let player = self.get(Field::Player(0)) as u32;
            let [x, y, z] = POSITION.map(|p| self.get(p(player)));
            let depth = self.get(Field::Depth(player));
            let scroll = SCROLL.map(|p| self.get(p));
            let v = Chain(0xc00, true).sub(depth).sub(z).sub(scroll[1]).sub(72);
            self.set(POINTER[1], (v.0 >> 2).swap_bytes());
            let v = Chain(y.wrapping_add(0x600), true);
            let v = v.sub(x).sub(scroll[0]).sub(16);
            self.set_pointer_x((v.0 >> 2).swap_bytes().into())
        }
        let origin = if shape == WEAPON {
            [0x5e4, 0xbe8]
        } else {
            [0x600, 0xc00]
        };
        for (p, v) in ORIGIN.into_iter().zip(origin) {
            self.set(p, v)
        }
        self.host.mouse.shape = shape;
        if start && let Some((x, y)) = self.host.mouse.target() {
            self.set_pointer_x(x);
            self.set(POINTER[1], y)
        }
        self.set(Field::PointerUpload(0), shape);
        self.set(Field::PointerShape(0), shape);
        self.drawing_time(if start { 330 } else { 60 })
    }
    pub(crate) fn hide_cursor(&mut self) -> Result {
        self.host.mouse.shape = 0;
        self.host.mouse.roams = false;
        self.set(Field::PointerShape(0), 0);
        if self.get(Field::Focus(0)) < 0x8000 {
            self.release()?
        }
        Ok(())
    }
    /// Stop pointing at anything and take the label away.
    pub(crate) fn release(&mut self) -> Result {
        let label = self.get(Field::PointerLabel(0));
        self.close_window(label)?;
        self.set(Field::Focus(0), NONE);
        self.set(Field::PointerTarget(0), NONE);
        self.drawing_time(60)
    }

    /// Screen position of an actor if its box contains the cursor.
    fn under_cursor(&mut self, a: u32, at: [u16; 2]) -> Option<[u16; 2]> {
        if self.get(Field::Sequence(a)) == 0 {
            return None;
        }
        let kind = self.get(Field::Kind(a));
        // The player only answers to spells, or where a script allows it.
        if kind == 11
            && self.get(Field::PointerShape(0)) != SPELL
            && self.get(Field::AimingSpell(0)) | self.get(Field::PlayerSelectable(0)) == 0
        {
            return None;
        }
        if self.label_of(kind) == NONE {
            return None;
        }
        let [left, right, top, bottom, height] = [
            Field::BoundLeft(a),
            Field::BoundRight(a),
            Field::BoundTop(a),
            Field::BoundBottom(a),
            Field::ActorHeight(a),
        ]
        .map(|p| self.get(p));
        let mut y = self.get(ORIGIN[1]);
        for p in [Field::Depth(a), Field::Z(a), SCROLL[1]] {
            let v = self.get(p);
            y = y.wrapping_sub(v)
        }
        if y >= 0x8000 {
            return None;
        }
        let y = y / 4;
        let low = (y << 1).wrapping_sub(left).wrapping_sub(top);
        if low >= 0x8000 || low / 2 < at[1] {
            return None;
        }
        let high = y.wrapping_sub(height) << 1;
        let high = high.wrapping_sub(right).wrapping_sub(bottom);
        if high < 0x8000 && high / 2 >= at[1] {
            return None;
        }
        let mut x = self.get(ORIGIN[0]).wrapping_add(self.get(Field::Y(a)));
        for p in [Field::X(a), SCROLL[0]] {
            let v = self.get(p);
            x = x.wrapping_sub(v)
        }
        if self.host.mouse.sides {
            // Any place beside the screen counts as well.
            let x = x as i16 >> 2;
            let [left, right, top, bottom] = [left, right, top, bottom].map(|v| v as i16);
            let at = at[0] as i16;
            let (start, end) = (x + top - right, x - left + bottom);
            return (start < at && at <= end).then_some([x as u16, y]);
        }
        // Left of the screen this divides by 16, which misses such actors.
        let x = if x < 0x8000 {
            x >> 2
        } else {
            (x >> 2 | 0xc000) >> 2
        };
        let end = x.wrapping_sub(left).wrapping_add(bottom);
        if end >= 0x8000 || end < at[0] {
            return None;
        }
        let start = x.wrapping_add(top).wrapping_sub(right);
        (start >= 0x8000 || start < at[0]).then_some([x, y])
    }
    fn label_of(&self, kind: u16) -> u16 {
        self.rom.u16(Asset::Kinds + kind.wrapping_mul(6) as usize)
    }
    /// Find what the cursor points at and label it.
    pub(crate) fn point(&mut self) -> Result {
        let last = self.get(Field::LastActor(0));
        let mut found = None;
        if last < 0x8000 {
            let at = [(self.pointer_x() >> 8) as u16, self.get(POINTER[1]) >> 8];
            for i in (0..last as u32 + 2).step_by(2).rev() {
                let a = self.get(Field::Active(i)) as u32;
                self.drawing_time(300)?;
                if let Some(place) = self.under_cursor(a, at) {
                    found = Some((a, at, place));
                    break;
                }
            }
        }
        let focus = self.get(Field::Focus(0));
        let Some((a, at, place)) = found else {
            if focus < 0x8000 {
                self.release()?
            }
            return Ok(());
        };
        let kind = self.get(Field::Kind(a));
        if focus < 0x8000 {
            if focus == kind && self.get(Field::PointerTarget(0)) == a as u16 {
                // The hand must not be dragged along during a walk.
                let walking = self.host.mouse.roams && self.get(Field::Standing(0)) == 0;
                for i in 0..2 {
                    if self.host.mouse.active || walking {
                        self.set(GRIP[i], place[i].wrapping_sub(at[i]));
                        continue;
                    }
                    let v = place[i].wrapping_sub(self.get(GRIP[i]));
                    if i == 0 && self.host.mouse.sides {
                        let v = i32::from(v as i16);
                        if !(-MARGIN..WIDTH as i32 + MARGIN).contains(&v) {
                            return self.release();
                        }
                        self.set_pointer_x(v << 8);
                        continue;
                    }
                    if v >= 255 {
                        return self.release();
                    }
                    if i == 0 {
                        self.aside = 0
                    }
                    self.set(POINTER[i], v.swap_bytes())
                }
                return Ok(());
            }
            self.release()?
        }
        for i in 0..2 {
            self.set(GRIP[i], place[i].wrapping_sub(at[i]))
        }
        self.set(Field::Focus(0), kind);
        self.set(Field::PointerTarget(0), a as u16);
        let label = if self.get(Field::Flags(a)) & 3 == 3 {
            let object = self.get(Field::Item(a));
            let member = self.member(object);
            self.data16(Asset::MemberNames + member)
        } else {
            self.label_of(kind)
        };
        self.set(Field::Argument(0), label);
        let width = self.text_width(label)?.wrapping_add(24) >> 3;
        for (i, v) in [30u16.wrapping_sub(width), 23, width, 3, 0x800]
            .into_iter()
            .enumerate()
        {
            self.set(Field::Argument(2 * i as u32), v)
        }
        self.window_call(Service::OpenWindow)?;
        let window = self.get(Field::Argument(0));
        self.set(Field::PointerLabel(0), window);
        self.label(label)
    }

    /// Let the player move the cursor until they press a button.
    fn aim_cursor(&mut self) -> Result {
        // The scene stands still, so the directions cannot walk.
        self.host.mouse.free = false;
        loop {
            self.next_input()?;
            self.move_cursor()?;
            if self.get(Field::Pressed(0)) & 0xc0c0 != 0 {
                return Ok(());
            }
        }
    }
    fn focused(&mut self) -> Option<u16> {
        (self.get(Field::Focus(0)) < 0x8000).then(|| self.get(Field::PointerTarget(0)))
    }
    fn chosen(&mut self, choice: Option<u16>) -> Result<u16> {
        self.hide_cursor()?;
        self.controller_edges()?;
        Ok(choice.unwrap_or(NONE))
    }
    fn uncover_unless_casting(&mut self) -> Result {
        if self.get(Field::MenuOpen(0)) == 0 {
            self.uncover_windows()?
        }
        Ok(())
    }
    fn pick_any(&mut self) -> Result<u16> {
        self.show_cursor(HAND, true)?;
        self.aim_cursor()?;
        let choice = self.focused();
        self.chosen(choice)
    }
    /// Something that can be attacked, for a spell.
    fn pick_target(&mut self) -> Result<u16> {
        if self.get(Field::MenuOpen(0)) != 0 {
            self.close_portraits()?
        }
        self.cover_windows()?;
        self.show_cursor(SPELL, true)?;
        let choice = loop {
            self.aim_cursor()?;
            let choice = self.focused();
            match choice {
                Some(a) if self.get(Field::Flags(a as u32)) < 0x8000 => {}
                _ => break choice,
            }
        };
        if let Some(target) = choice {
            self.uncover_unless_casting()?;
            self.set(Field::LastTarget(0), target);
            return self.chosen(choice);
        }
        self.hide_cursor()?;
        self.uncover_unless_casting()?;
        self.set(Field::LastTarget(0), NONE);
        self.controller_edges()?;
        Ok(NONE)
    }
    /// Something within reach of the player.
    fn pick_nearby(&mut self) -> Result<u16> {
        self.show_cursor(HAND, true)?;
        self.aim_cursor()?;
        if let Some(a) = self.focused() {
            let player = self.get(Field::Player(0)) as u32;
            let [dx, dy, dz] = POSITION.map(|p| {
                (self.get(p(player)).wrapping_sub(self.get(p(a as u32))) as i16).unsigned_abs()
            });
            if dx.wrapping_add(dy) <= 128 && dz <= 128 {
                self.uncover_unless_casting()?;
                return self.chosen(Some(a));
            }
            // "Too far away", for 60 ticks.
            for (i, v) in [2, 2, 12, 3, 0, 0, 60].into_iter().enumerate() {
                self.set(Field::Argument(2 * i as u32), v)
            }
            self.message()?;
        }
        self.hide_cursor()?;
        self.uncover_unless_casting()?;
        self.controller_edges()?;
        Ok(NONE)
    }
    /// Walk to a point on the floor the player is on.
    fn walk_to_chosen(&mut self, a: u32, direct: bool) -> Result {
        self.set(Field::Mode(a), direct as u16);
        self.cover_windows()?;
        self.show_cursor(HAND, true)?;
        self.aim_cursor()?;
        self.uncover_windows()?;
        let across = (self.pointer_x() >> 6) as i16;
        let down = self.get(POINTER[1]) >> 6;
        let scroll = SCROLL.map(|p| self.get(p));
        let z = self.get(Field::Z(a));
        let v = Chain(((across >> 1) as u16).wrapping_add(0x900), true);
        let v = v.sub(scroll[1]).sub(down).sub(z);
        let y = (v.0 << 1).wrapping_add(scroll[0]) >> 1;
        self.set(Field::GoalY(a), y);
        let x = Chain(y.wrapping_add(0x600), true);
        self.set(Field::GoalX(a), x.sub(across as u16).sub(scroll[0]).0);
        self.set(Field::Walk(a), 1);
        self.hide_cursor()
    }

    /// Leave the conversation or character screen for the scene.
    pub(crate) fn close_portraits(&mut self) -> Result {
        self.cover_portraits()?;
        self.devices.set_sprite_tiles(0);
        self.reload_frames()?;
        self.next_vblank()?;
        // Tiles of the cursor's upper and lower half.
        for (dest, source) in [(0, Asset::HandTiles + 0), (0x100, Asset::HandTiles + 0x200)] {
            self.devices.queue_tiles(dest, Source::Asset(source), 64);
        }
        self.drawing_time(200)?;
        self.controller_edges()?;
        self.build_sprites()
    }

    /// Offer the actions an actor listens for. Zero without a choice.
    fn choose_verb(&mut self, events: u16) -> Result<u16> {
        Ok(self.choose_action(events, &[], false)?.0)
    }
    /// The same, with items that work on the actor, and Talk in bold if there is
    /// something new to hear. Returns an event or an item.
    pub(crate) fn choose_action<'a>(
        &mut self,
        events: u16,
        items: &'a [QuickItem],
        news: bool,
    ) -> Result<(u16, Option<&'a QuickItem>)> {
        // Events, label and the button that picks it directly.
        const VERBS: [(u16, u16, u16); 10] = [
            (0x80, 0x7117, 0x20),
            (0x10, 0x7104, 0x10),
            (0x02, 0x70cc, 0),
            (0x20, 0x7110, 0),
            (0x40, 0x7113, 0),
            (0x100, 0x7121, 0),
            (0x600, 0x7147, 0),
            (0x200, 0x7124, 0x10),
            (0x400, 0x712f, 0x10),
            (0x2000, 0x713b, 0),
        ];
        let remote = self.get(Field::Remote(0));
        let events = if remote != 0 { remote } else { events };
        self.set(Field::Temp2(0), events);
        let mut verbs = vec![(0, 0x70c8, 0)];
        for verb in VERBS.into_iter().chain([(0x4000, 0x7141, 0)]) {
            let both = events & 0x600 == 0x600;
            if events & verb.0 == verb.0 && !(both && matches!(verb.0, 0x200 | 0x400)) {
                verbs.push(verb)
            }
        }
        for (i, &(event, label, button)) in verbs.iter().enumerate() {
            let i = 2 * i as u32;
            self.set(Field::VerbLabel(i), label);
            self.set(Field::VerbEvent(i), event);
            self.set(Field::VerbButton(i), button)
        }
        let style = |verb: &(u16, u16, u16)| Style {
            bold: news && verb.0 == 2,
            text: None,
        };
        let mut styles: Vec<_> = verbs.iter().map(style).collect();
        let mut width = 11;
        let items = &items[..items.len().min(ROWS - verbs.len())];
        for (i, item) in items.iter().enumerate() {
            let i = 2 * (verbs.len() + i) as u32;
            self.set(Field::VerbLabel(i), item.label);
            self.set(Field::VerbButton(i), 0);
            let verb = if item.verb == GIVE { 0x7113 } else { 0x7121 };
            let [verb, name] = [verb, item.label].map(|id| {
                // A mod may have renamed it.
                let changed = self.scripts.as_mut().and_then(|s| s.replacement(id));
                changed.map_or_else(
                    || self.plain_text(id),
                    |text| String::from_utf8_lossy(&text).into_owned(),
                )
            });
            let text = format!("{} {}", verb.trim(), name.trim());
            let pixels: u16 = text.bytes().map(|c| self.letter_width(c)).sum();
            styles.push(Style {
                bold: false,
                text: Some(text),
            });
            // The border, the marker and a little space.
            width = width.max(pixels.div_ceil(8) + 4)
        }
        self.drawing_time(900)?;
        let count = verbs.len() + items.len();
        if count < 2 {
            return Ok((0, None));
        }
        self.set(Field::VerbLabel(2 * count as u32), 0);
        let height = if items.is_empty() {
            count
        } else {
            count.min(8)
        };
        let window = self.window(12, 3, width.min(30), height as u16 + 2)?;
        self.set(Field::Temp3(0), window);
        let labels = Words::Field(Field::VerbLabel);
        let buttons = Words::Field(Field::VerbButton);
        let place = (window, 1, 0);
        let choice = self.styled_list(ListMode::Hotkey, place, labels, 8, Some(buttons), styles)?;
        let choice = if choice == NONE { 0 } else { choice };
        let item = (choice as usize)
            .checked_sub(verbs.len())
            .map(|i| &items[i]);
        let event = match item {
            Some(_) => 0,
            None => self.get(Field::VerbEvent(2 * choice as u32)),
        };
        self.close_window(window)?;
        self.set(Field::Remote(0), 0);
        Ok((event, item))
    }

    pub(crate) fn cursor_service(&mut self, entry: Service, a: u32) -> Result<bool> {
        let result = match entry {
            Service::ShowCursor
            | Service::ShowWeaponCursor
            | Service::ShowSpellCursor
            | Service::AimWeapon
            | Service::AimSpell => {
                let shape = match entry {
                    Service::ShowCursor => HAND,
                    Service::ShowWeaponCursor | Service::AimWeapon => WEAPON,
                    _ => SPELL,
                };
                let start = matches!(
                    entry,
                    Service::ShowCursor | Service::ShowWeaponCursor | Service::ShowSpellCursor
                );
                self.show_cursor(shape, start)?;
                None
            }
            Service::HideCursor => {
                self.hide_cursor()?;
                None
            }
            Service::PickTargetAny => Some(self.pick_any()?),
            Service::PickTarget => Some(self.pick_target()?),
            Service::PickNearbyActor => Some(match self.quick_target() {
                Some(target) => target,
                None => self.pick_nearby()?,
            }),
            Service::PickNearbyQuietly | Service::PickNearbyObject | Service::PickNearby => {
                // Two of them also let the player pick themselves.
                if entry != Service::PickNearbyObject {
                    self.set(Field::PlayerSelectable(0), NONE)
                }
                let mut choice = match self.quick_target() {
                    Some(target) => target,
                    None => self.pick_nearby()?,
                };
                if entry != Service::PickNearbyQuietly && choice < 0x8000 {
                    choice = self.get(Field::Item(choice as u32))
                }
                if entry != Service::PickNearbyObject {
                    self.set(Field::PlayerSelectable(0), 0)
                }
                Some(choice)
            }
            Service::WalkToChosenPoint | Service::WalkDirectToChosenPoint => {
                self.walk_to_chosen(a, entry == Service::WalkDirectToChosenPoint)?;
                None
            }
            Service::ChooseVerb => {
                self.set(Field::Remote(0), 0);
                Some(match self.quick_verb(a as u16) {
                    Some(verb) => verb,
                    None => self.choose_verb(a as u16)?,
                })
            }
            Service::CloseInventory => {
                self.close_portraits()?;
                self.set(Field::ItemDone(0), NONE);
                self.cover_windows()?;
                None
            }
            _ => return self.control_service(entry, a),
        };
        if let Some(value) = result {
            self.set(Field::Argument(0), value)
        }
        Ok(true)
    }
}
