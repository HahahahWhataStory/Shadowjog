//! Items offered in the menu of what they work on. Not part of the original.
//!
//! What an item works on is only known to its script. So the script is tried
//! without its effects: questions about the game get their answers, the target
//! is the one pointed at, and the first thing the script would do to the game
//! decides. A message means that the item is no use here.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::scripts::dispatch::Service;
use crate::scripts::lua::Request;
use crate::state::Field;

pub(crate) const GIVE: u16 = 0x40;
pub(crate) const USE: u16 = 0x100;
const NONE: u16 = 0xffff;
const TIMEOUT: u16 = 1;
/// Requests after which a script is given up.
const PATIENCE: usize = 500;

pub(crate) struct QuickItem {
    pub object: u16,
    pub label: u16,
    pub verb: u16,
}
/// The answers for the script of an item chosen from the menu of its target.
pub(crate) struct Quick {
    /// Zero once the script has asked for it.
    verb: u16,
    target: u16,
    object: u16,
}

impl Game<'_> {
    pub(crate) fn quick_items(&mut self, target: u16) -> Result<Vec<QuickItem>> {
        let object = self.get(Field::Item(target as u32));
        // Scripts ask about the actor of their item, which is not there yet.
        let free = (0..88)
            .step_by(2)
            .rev()
            .find(|&a| self.get(Field::Kind(a)) >= 0x8000);
        let (true, true, Some(slot)) = (self.host.settings.quick_items, object < 0x8000, free)
        else {
            return Ok(vec![]);
        };
        self.at_once(|g| {
            let fields = [Field::Item(slot), Field::Record(slot), Field::MenuActor(0)];
            let fields = fields
                .into_iter()
                .chain((0..8).map(|i| Field::Argument(2 * i)));
            let kept: Vec<_> = fields.map(|f| (f, g.get(f))).collect();
            let player = g.get(Field::Player(0));
            g.set(Field::MenuActor(0), player);
            let owner = g.get(Field::Item(player as u32));
            let phase = g.get(Field::StoryPhase(0)) & 127;
            let mut items = vec![];
            for item in g.inventory_items(owner, phase, 0) {
                g.set(Field::Item(slot), item.id);
                let record = g.rom.object_record(item.id);
                g.set(Field::Record(slot), record.0);
                for verb in [GIVE, USE] {
                    if g.would_work(slot as u16, target, verb)? {
                        items.push(QuickItem {
                            object: item.id,
                            label: item.label,
                            verb,
                        })
                    }
                }
            }
            for (field, v) in kept {
                g.set(field, v)
            }
            Ok(items)
        })
    }
    /// Ask a service that only reads.
    fn ask(&mut self, entry: Service, args: &[u16]) -> Result<u16> {
        for (i, &v) in args.iter().enumerate() {
            self.set(Field::Argument(2 * i as u32), v)
        }
        if !self.actor_service(entry)? {
            self.call_service(entry)?
        }
        Ok(self.get(Field::Argument(0)))
    }
    fn would_work(&mut self, item: u16, target: u16, verb: u16) -> Result<bool> {
        let object = self.get(Field::Item(item as u32));
        let script = self.rom.u16(Asset::Objects + 5 + object as usize);
        let Some(scripts) = self
            .scripts
            .as_ref()
            .filter(|s| s.arguments(script).is_some())
        else {
            return Ok(false);
        };
        let mut calls = vec![scripts.trial(script)?];
        let mut input = vec![item];
        let mut story: Vec<(u16, u16)> = vec![];
        let (mut asked, mut picked) = (false, false);
        for _ in 0..PATIENCE {
            let Some(call) = calls.last() else {
                // It ended without a message. Only the story may have changed.
                let mut changed = false;
                for (variable, v) in story {
                    changed |= self.ask(Service::GetStory, &[variable])? != v
                }
                return Ok(picked && changed);
            };
            // A script that fails here will report it when it is used.
            let Ok(request) = self.scripts.as_mut().unwrap().try_step(call, &input) else {
                return Ok(false);
            };
            let (id, args) = match request {
                Request::Service(id, args) => (id, args),
                Request::Child(id, args) => {
                    let known = self.scripts.as_ref().unwrap();
                    if known.arguments(id).is_none() {
                        return Ok(false);
                    }
                    calls.push(known.trial(id)?);
                    input = args;
                    continue;
                }
                Request::Get(variable) => {
                    input = vec![variable.read(self)];
                    continue;
                }
                Request::Set(..) | Request::Music(..) => {
                    input = vec![];
                    continue;
                }
                Request::Finish(value) => {
                    calls.pop();
                    input = vec![value.unwrap_or(0)];
                    continue;
                }
            };
            let Some(&entry) = Service::ALL.get(id as usize) else {
                return Ok(false);
            };
            let arg = |i: usize| args.get(i).copied().unwrap_or(0);
            let pure = self.scripts.as_ref().unwrap().only_reads(id);
            let answer = match entry {
                Service::ChooseVerb if !asked && arg(0) & verb != 0 => {
                    asked = true;
                    verb
                }
                Service::Wait if arg(0) & TIMEOUT != 0 => TIMEOUT,
                Service::PickNearby | Service::PickNearbyObject if asked && !picked => {
                    picked = true;
                    self.get(Field::Item(target as u32))
                }
                Service::PickNearbyActor | Service::PickNearbyQuietly if asked && !picked => {
                    picked = true;
                    target
                }
                Service::GetStory => match story.iter().find(|s| s.0 == arg(0)) {
                    Some(s) => s.1,
                    None => self.ask(entry, &args)?,
                },
                Service::SetStory => {
                    story.retain(|s| s.0 != arg(0));
                    story.push((arg(0), arg(1)));
                    0
                }
                _ if pure => self.ask(entry, &args)?,
                // The line "Use on:".
                Service::Message if !picked => 0,
                Service::CloseMenus
                | Service::CloseMessages
                | Service::PlaySound
                | Service::SetSoundLevel
                | Service::Remove => 0,
                // Healing and trading work with anyone of a kind, not just here.
                Service::Message | Service::Heal | Service::Converse => return Ok(false),
                _ if !picked => return Ok(false),
                // Unlocking what is unlocked would do nothing.
                Service::AddState | Service::KeepState | Service::SetState => {
                    let old = self.ask(Service::GetState, &args[..1])?;
                    if changes(entry, old, arg(1)) {
                        return Ok(true);
                    }
                    0
                }
                Service::AddObjectState | Service::KeepObjectState | Service::SetObjectState => {
                    let old = self.ask(Service::GetObjectState, &args[..1])?;
                    if changes(entry, old, arg(1)) {
                        return Ok(true);
                    }
                    0
                }
                _ => return Ok(true),
            };
            input = vec![answer]
        }
        Ok(false)
    }

    /// Start the script of an item, with its questions answered.
    pub(crate) fn use_quick_item(&mut self, item: &QuickItem, target: u16) -> Result {
        let on = self.get(Field::Item(target as u32));
        self.mark(&format!("Quick item ${:04X} on ${on:04X}", item.object));
        let player = self.get(Field::Player(0));
        self.set(Field::MenuActor(0), player);
        self.set(Field::CloseMenus(0), 0);
        self.quick = Some(Quick {
            verb: item.verb,
            target,
            object: on,
        });
        self.spawn_item(item.object)?;
        self.run_head()
    }
    pub(crate) fn quick_verb(&mut self, events: u16) -> Option<u16> {
        let quick = self.quick.as_mut()?;
        let verb = std::mem::take(&mut quick.verb);
        (events & verb != 0).then_some(verb)
    }
    /// The target, if the script has asked for the verb and it is still there.
    pub(crate) fn quick_target(&mut self) -> Option<u16> {
        let quick = self.quick.take_if(|q| q.verb == 0)?;
        let a = quick.target as u32;
        let there = self.get(Field::Kind(a)) < 0x8000 && self.get(Field::Item(a)) == quick.object;
        Some(if there { quick.target } else { NONE })
    }
}
fn changes(entry: Service, old: u16, v: u16) -> bool {
    let new = match entry {
        Service::AddState | Service::AddObjectState => old | v,
        Service::KeepState | Service::KeepObjectState => old & v,
        _ => v,
    };
    new & 255 != old & 255
}

#[cfg(test)]
mod tests {
    use super::*;
    const JAKE: u16 = 0x8b2;

    /// A scene with nothing but the player and one other actor.
    fn stage() -> Game<'static> {
        let mut g = crate::test_game(usize::MAX);
        g.scripts = Some(crate::test_scripts());
        g.host.settings.quick_items = true;
        for a in (0..88).step_by(2) {
            g.set(Field::Kind(a), NONE)
        }
        g.clear_tasks();
        g.set(Field::LastEnemy(0), NONE);
        g.set(Field::StoryPhase(0), 127);
        g.set(Field::Player(0), 0);
        g.set(Field::Kind(0), 11);
        g.set(Field::Item(0), JAKE);
        g.set(Field::Kind(2), 1);
        g
    }
    fn own(g: &mut Game, object: u16) {
        let record = g.rom.object_record(object);
        record.transfer(g, object, JAKE)
    }
    fn offers(g: &mut Game, on: u16) -> Vec<(u16, u16)> {
        g.set(Field::Item(2), on);
        let record = g.rom.object_record(on);
        g.set(Field::Record(2), record.0);
        let items = g.quick_items(2).unwrap();
        items.into_iter().map(|i| (i.object, i.verb)).collect()
    }

    #[test]
    #[ignore = "needs ROM assets"]
    fn items_are_offered_where_they_work() {
        let mut g = stage();
        // The iced tea, for the thirsty patron.
        assert_eq!(offers(&mut g, 0x185d), []);
        let carried = [
            0xbd7, 0xbc2, 0x237, 0x999, 0x62e, 0x32c, 0x395, 0x105a, 0x1688, 0x658,
        ];
        for object in carried {
            own(&mut g, object)
        }
        let before = g.devices.save_image();
        for (on, item) in [
            (0x185d, Some((0xbd7, GIVE))), // club patron, iced tea
            (0xfce, Some((0x237, GIVE))),  // heavy bouncer, tickets
            (0x149, Some((0x999, GIVE))),  // Vladimir, magic fetish
            (0x14a5, Some((0xbc2, USE))),  // door, iron key
            (0x635, Some((0x62e, USE))),   // safe, safe key
            (0x14eb, Some((0x1688, USE))), // door, crowbar
            (0xbc9, Some((0x395, USE))),   // sick shaman, slap patch
            (0x12d, Some((0x658, USE))),   // water fountain, bottles
            (0x188, None),                 // the vampire is too strong for the stake
            (0x1458, None),                // a runner takes patches, like anyone
            (0x1482, None),                // a key is no use on a key
        ] {
            let expected: Vec<_> = item.into_iter().collect();
            assert_eq!(offers(&mut g, on), expected, "{on:04X}");
        }
        // Trying changed nothing.
        assert!(g.devices.save_image() == before);
        // What is done is not offered again.
        for (on, bits) in [(0x14a5, 0x80), (0x188, 0x80)] {
            g.ask(Service::AddObjectState, &[on, bits]).unwrap();
        }
        assert_eq!(offers(&mut g, 0x14a5), []);
        assert_eq!(offers(&mut g, 0x188), [(0x32c, USE)]);
        g.host.settings.quick_items = false;
        assert_eq!(offers(&mut g, 0x185d), []);
    }

    /// Point at an actor from close by and press these buttons, 20 frames apart.
    fn activate(g: &mut Game, object: u16, buttons: &[u16]) -> usize {
        let a = (0..88)
            .step_by(2)
            .find(|&a| g.get(Field::Kind(a)) < 0x8000 && g.get(Field::Item(a)) == object)
            .unwrap();
        let player = g.get(Field::Player(0)) as u32;
        for p in crate::state::POSITION {
            let v = g.get(p(a));
            g.set(p(player), v)
        }
        let y = g.get(Field::Y(a));
        g.set(Field::Y(player), y + 100);
        // Let the camera follow.
        for _ in 0..100 {
            g.tick().unwrap();
        }
        g.show_cursor(crate::play::cursor::HAND, true).unwrap();
        let found = (3..206).step_by(4).any(|y| {
            (3..239).step_by(4).any(|x| {
                g.set(Field::PointerPosition(0), x << 8);
                g.set(Field::PointerPosition(2), y << 8);
                g.point().unwrap();
                g.get(Field::Focus(0)) < 0x8000 && g.get(Field::PointerTarget(0)) == a as u16
            })
        });
        assert!(found, "{object:04X} is not on the screen");
        let start = g.host.time() + 20;
        for (i, &button) in buttons.iter().enumerate() {
            let at = start + 20 * i;
            g.host.events.extend([(at, button), (at + 1, button)]);
        }
        let end = start + 20 * buttons.len() + 60;
        while g.host.time() < end {
            g.tick().unwrap();
        }
        start
    }
    const B: u16 = 0x8000;
    const SELECT: u16 = 0x2000;
    const DOWN: u16 = 0x400;

    /// In the Grim Reaper Club. QUICK_CAPTURES=1 stores pictures of the menus.
    #[test]
    #[ignore = "needs ROM assets"]
    fn the_club() {
        let mut g = crate::test_game(3000);
        g.scripts = Some(crate::test_scripts());
        g.host.settings.quick_items = true;
        g.host.settings.new_topics = true;
        g.host.settings.instant_text = true;
        g.devices.enable_fast_assets();
        g.devices.frame_events(false, true);
        g.boot_spc().unwrap();
        g.begin(crate::story::title::Choice::New).unwrap();
        g.load_scene(5).unwrap();
        // Jake wakes up in the first scene, which is left out here.
        for (i, v) in [11, 358, 501, 64, 6, JAKE, 50].into_iter().enumerate() {
            g.set(Field::Argument(2 * i as u32), v)
        }
        g.join_party().unwrap();
        for _ in 0..100 {
            g.tick().unwrap();
        }
        let now = g.host.time();
        if std::env::var("QUICK_CAPTURES").is_ok() {
            g.host.capture = (now..now + 4000).step_by(20).collect()
        }

        own(&mut g, 0xbd7);
        // Exit, Examine, Talk, Give.
        activate(&mut g, 0x185d, &[B, DOWN, DOWN, DOWN, B]);
        let tea = g.rom.object_record(0xbd7);
        assert_eq!(tea.owner(&mut g), 0x185d);
        assert!(g.quick.is_none());

        // Exit, Talk. Then Exit, Talk, Ask about. He knows of hitmen, not of Akimi.
        for word in [0, 0x17, 0x2a] {
            g.learn(word).unwrap()
        }
        let manager = 0x0a;
        assert!(!g.unheard(manager, 0));
        assert!(g.unheard(manager, 0x17) && g.unheard(manager, 0x2a));
        // The bar is between them, so he is spoken to from afar.
        let mut buttons = vec![B, DOWN, B, 0, 0, 0, DOWN, DOWN, B, 0, DOWN, 0, B, 0, 0];
        buttons.extend([DOWN, DOWN, B, 0, 0, SELECT, 0]);
        activate(&mut g, 0x1872, &buttons);
        assert!(!g.unheard(manager, 0x17) && g.unheard(manager, 0x2a));
    }
}
