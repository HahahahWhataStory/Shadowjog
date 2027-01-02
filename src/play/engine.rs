//! Going from scene to scene, and what happens in every tick of one.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::scripts::dispatch::Service;
use crate::state::{Byte, Field, Ref};
use crate::story::title::Choice;

impl Game<'_> {
    /// Data behind a pointer or in a table, and the time to read it.
    pub(crate) fn data8(&mut self, place: impl Into<Place>) -> u8 {
        self.devices.data(place.into())
    }
    pub(crate) fn data16(&mut self, place: impl Into<Place>) -> u16 {
        let place = place.into();
        u16::from_le_bytes([self.data8(place), self.data8(place + 1)])
    }
    /// Follow a reference to another asset.
    pub(crate) fn follow(&mut self, place: impl Into<Place>) -> Place {
        let place = place.into();
        let low = self.data16(place);
        Place::linked(self.data8(place + 2), low)
    }

    /// The reference CPU has a sentinel return on its emulated stack.
    pub(crate) fn call_service(&mut self, entry: Service) -> Result {
        self.devices.elapse(16);
        self.devices.fast_work = true;
        self.other_service(entry)?;
        self.devices.fast_work = false;
        self.devices.elapse(34);
        self.present_frame()
    }
    pub(crate) fn present_frame(&mut self) -> Result {
        if self.devices.frame_number() as usize + self.host.powered > self.host.frame {
            self.host.present(&mut self.devices)?
        }
        Ok(())
    }
    fn other_service(&mut self, entry: Service) -> Result {
        match entry {
            Service::Random => self.random_word(),
            Service::OpenWindow
            | Service::CloseWindow
            | Service::ClearWindow
            | Service::WaitForButton => self.window_call(entry),
            Service::CharacterMenu | Service::OwnCharacterMenu => self.pause(entry),
            Service::Confirm | Service::SaveMenu => self.prompt(entry),
            Service::LearnKeyword
            | Service::KnowsKeyword
            | Service::Say
            | Service::SayMore
            | Service::Converse => self.conversation_call(entry),
            Service::HideCursor => self.hide_cursor(),
            Service::Message => self.message().map(drop),
            Service::CloseMessages => self.close_messages(),
            Service::PrintNumber | Service::PrintLongNumber => {
                self.print_number(entry == Service::PrintLongNumber)
            }
            Service::PlaySound => self.sound_service(),
            Service::SetSoundLevel => {
                let (volume, actor) = (self.get(Field::Argument(2)), self.get(Field::Argument(0)));
                self.music_volume(volume, actor)
            }
            _ => Err(format!("unhandled game service {entry:?}")),
        }
    }
    pub(crate) fn init_engine(&mut self) -> Result {
        self.devices.frame_events(false, false);
        self.devices.set_line_channels(0);
        self.set_up()?;
        self.clear_tasks();
        self.set(Field::SceneRequest(0), 0xffff);
        self.set(Field::MenuOpen(0), 0);
        self.set(Field::ActiveTrack(0), 0xffff);
        self.set(Field::LoadedSample(0), 0);
        self.set(Field::EffectChannels(0), 0);
        self.set_handler(crate::story::stage::Handler::Gameplay);
        self.devices.frame_events(true, true);
        let layers = self.low(Field::MainLayers(0));
        self.set_low(Field::MainLayers(0), layers | 0x13);
        self.devices.clear_text_scroll();
        Ok(())
    }
    pub(crate) fn load_scene(&mut self, id: u16) -> Result {
        self.host.mouse.shape = 0;
        self.host.mouse.placed = false;
        self.quick = None;
        self.mark(&format!("LoadScene ${id:04X}"));
        self.set(Field::Scene(0), id);
        let template = self.enter_world(id)?;
        let record = Asset::Scenes + 9 * template as usize;
        // The scene's data is in one of two banks.
        let start = self.rom.u16(record);
        if start == 0xffff {
            return Err(format!("there is no scene ${template:03X}"));
        }
        let bank = 0x99 + (start >> 15) as u8;
        self.set_place(Ref::Scene, Place::linked(bank, start | 0x8000));
        self.devices.elapse(72);
        self.start_fade(0xfffe);
        self.hide_cursor()?;
        self.clear_tasks();
        let descriptor = self.place(Ref::Scene);
        let mut music = self.data8(descriptor + 1) as u16;
        let file = self
            .scripts
            .as_ref()
            .and_then(|s| s.scene_music.get(&id))
            .cloned();
        // A file belongs to this scene only. Inherit the underlying bank
        // track when the next scene says to keep the previous music.
        if music == 255 && (file.is_some() || self.devices.music.player.is_some()) {
            let old = if self.get(Field::LastEnemy(0)) < 0x8000 {
                self.get(Field::CombatTrack(0))
            } else {
                self.get(Field::ActiveTrack(0))
            };
            music = if old == 0xffff { 0 } else { old & 0xff };
        }
        // Let the track run on only if this scene keeps it. With music off or
        // an enemy left over, always stop it.
        if self.get(Field::MusicSetting(0)) & 2 == 0
            || self.get(Field::LastEnemy(0)) < 0x8000
            || file.is_some()
            || (music != 255 && music != self.get(Field::ActiveTrack(0)))
        {
            self.stop_music()?;
        }
        self.devices.music.player = None;
        let limits = self.data16(descriptor + 2);
        self.move_place(Ref::Limits, Place::linked(bank, limits));
        let map = self.data8(descriptor) as u16;
        self.load_map(map)?;
        self.blank()?;
        self.reset_tint();
        self.close_messages()?;
        self.clear_sprites()?;
        self.set(Field::Local0(0), self.rom.at(record + 2)[0] as u16);
        for (field, offset) in [
            (Field::Local1(0), 3),
            (Field::Local2(0), 5),
            (Field::Local3(0), 7),
        ] {
            self.set(field, self.rom.u16(record + offset))
        }
        if let Some([x, y, z, face]) = self.world.room.as_ref().map(|r| r.spawn) {
            for (f, v) in [
                (Field::Local1(0), x),
                (Field::Local2(0), y),
                (Field::Local3(0), z),
                (Field::Local0(0), face),
            ] {
                self.set(f, v);
            }
            if id >= crate::assets::world::FIRST {
                self.set_limits(None);
            }
        }
        self.place_party()?;
        self.place_objects()?;
        self.place_camera()?;
        // Nightfall can be switched on after the map has been drawn.
        let mut sources = (self.host.has_gpu()
            || self
                .scripts
                .as_ref()
                .is_some_and(|s| s.effects.has(id, map)))
        .then(|| vec![crate::devices::picture::TileSources::EMPTY; 1024]);
        self.draw_tiles(sources.as_deref_mut())?;
        let colors = self.get(Field::ColorsPending(0)).wrapping_add(1);
        self.set(Field::ColorsPending(0), colors);
        if self.world.room.as_ref().is_some_and(|r| r.blank) {
            self.clear_depths()?;
        }
        let level = self.level_tiles(map)?;
        self.draw_map(level)?;
        self.devices
            .change_map(|m| m.sources = sources.map(Into::into));
        self.load_surfaces();
        let enabled = self.get(Field::MusicSetting(0)) & 2 != 0;
        if enabled && let Some(file) = file {
            self.play_file(&file, music)?;
        } else if !enabled || self.get(Field::ActiveTrack(0)) == 0xffff {
            let track = if !enabled {
                0
            } else if music == 255 {
                self.get(Field::CombatTrack(0))
            } else {
                music
            };
            self.play_music(track)?;
        }
        self.build_boxes()?;
        self.world_boxes()?;
        self.reset_combat();
        // Three count-prefixed arrays, with 14-, 14- and 6-byte records.
        let mut pos = self.place(Ref::Triggers);
        for (dest, stride) in [(Ref::Marks, 14), (Ref::Marks, 14), (Ref::Sight, 6)] {
            let n = self.data8(pos) as u32;
            pos += 1 + stride * n;
            self.move_place(dest, pos);
        }
        self.clear_trail()?;
        self.set(Field::SceneReady(0), 0);
        self.draw_windows()?;
        self.set(Field::SceneReady(0), 0xffff);
        self.start_fade(2);
        Ok(())
    }
    pub fn engine(&mut self, choice: Choice) -> Result {
        self.begin(choice)?;
        while self.tick()? {}
        self.devices.music.player = None;
        self.token = self.byte(Byte::SoundToken);
        self.devices.frame_events(false, true);
        self.devices.set_line_channels(0);
        self.devices.show_map(None);
        self.host.mouse.sides = false;
        crate::devices::video::reset(&mut self.devices);
        Ok(())
    }
    /// Get everything ready and load the first scene.
    pub(crate) fn begin(&mut self, choice: Choice) -> Result {
        self.mark(&format!("Engine {choice:?}"));
        if choice != Choice::Demo {
            let music = self.devices.save_byte(crate::state::save::SETTINGS + 2);
            self.set(Field::MusicSetting(0), music as u16);
        }
        self.set(Field::LoadedSample(0), 0);
        self.set(Field::ActiveTrack(0), 0);
        let start = self.host.frame;
        self.sound_bank(0)?;
        self.set(Field::EffectChannels(0), 3);
        self.command(15, 3)?;
        self.command(3, 0x808)?;
        self.until(start + 105)?;
        self.set_byte(Byte::SoundToken, self.token);
        self.devices.frame_events(false, true);
        self.devices.enable_fast_assets();
        self.set(Field::CountdownSeconds(0), 0xffff);
        let id = match choice {
            Choice::Slot(slot) => self.load_slot(slot)?,
            _ => {
                self.new_character()?;
                self.forget_heard();
                self.set_keyword(0, 255);
                self.set_keyword(1, 255);
                self.set(Field::StoryPhase(0), 1);
                self.set(Field::PartyLast(0), 0xfffe);
                if choice == Choice::Demo { 0xab } else { 3 }
            }
        };
        self.init_engine()?;
        self.load_scene(id)?;

        self.set(Field::LeaveEngine(0), 0);
        self.set(Field::StopEngine(0), 0);
        self.reset_tint();
        Ok(())
    }

    /// One gameplay update. Blocking operations may span several video frames.
    pub(crate) fn tick(&mut self) -> Result<bool> {
        self.next_vblank()?;
        self.tint()?;
        self.cycle_colors()?;
        self.controller_edges()?;
        if self.host.edit_requested()
            && let Some(next) = self.edit_map()?
        {
            while self.get(Field::TopWindow(0)) < 0x8000 {
                let top = self.get(Field::TopWindow(0));
                self.close_window(top)?;
            }
            self.set(Field::SceneRequest(0), 0xffff);
            self.load_scene(next)?;
            return Ok(true);
        }
        if self.host.reload_requested() && self.reload_scripts()? {
            return Ok(true);
        }
        if self.host.debug_key() && self.debug_menu()? {
            return self.change_scene();
        }
        if self.debug.info && self.host.frame.is_multiple_of(8) {
            self.debug_info()
        }
        self.host.mouse.free = true;
        self.move_cursor()?;
        self.interact()?;
        self.tasks()?;
        if self.triggers()? {
            return Ok(true);
        }
        if self.change_scene()? {
            return Ok(true);
        }
        self.quake()?;
        self.update_actors()?;
        self.follow_player()?;
        self.scroll_map()?;
        self.build_sprites()?;
        self.messages()?;
        self.countdown()?;
        Ok(self.get(Field::StopEngine(0)) == 0 && self.get(Field::LeaveEngine(0)) == 0)
    }
}
