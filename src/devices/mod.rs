//! The game clock, the picture and the sound chip. Everything the game does
//! takes a known time, so that it runs at the speed of the original.
pub(crate) mod audio;
pub(crate) mod line_effects;
pub(crate) mod music;
pub(crate) mod picture;
pub(crate) mod settings;
pub(crate) mod video;
use crate::assets::Place;
use crate::devices::line_effects::{Effect, LineEffects};
use crate::devices::picture::{Map, Picture, Video};
use crate::devices::settings::Setting;
use crate::state::State;
use crate::state::save::{PAYLOAD, Slot};
use crate::state::tables::{Buffer, Source};
use super_sabicom::{
    context::{Counter, Interrupt, InterruptCtrl, Timing},
    spc::Spc,
};

#[derive(Default)]
pub(crate) struct Clock {
    pub ticks: u64,
    beam: Counter,
    start: u64,
    reload: bool,
    line_due: bool,
    poll: bool,
    blank: bool,
    // The random routine alternates low and high samples.
    high_sample: bool,
    last_sample: u8,
    pub interrupts: InterruptCtrl,
}
impl Clock {
    /// Advance only the events used by frame waits, row effects, input and
    /// the random seed. Sound shares the master clock.
    pub fn advance_frame(&mut self) {
        let (mut frame, mut y, mut x) = {
            let c = self.counter();
            (c.frame, c.y, c.x)
        };
        loop {
            let short = frame & 1 != 0 && y == 240;
            let mut elapsed = self.ticks - self.start;
            if x < 134 && elapsed >= 536 {
                self.ticks += 40;
                elapsed += 40;
            }
            // Two long dots at the end of a normal line.
            let adjusted = if short {
                elapsed
            } else {
                elapsed - 2 * u64::from(elapsed >= 1296) - 2 * u64::from(elapsed >= 1314)
            };
            let end = (adjusted / 4).min(340) as u32;
            if x < 1 && end >= 1 && y == 225 {
                self.interrupts.set_nmi_flag(true)
            }
            self.reload |= y == 0 && x < 6 && end >= 6;
            self.poll |= y == 225 && x < 33 && end >= 33;
            self.line_due |= y <= 224 && x < 278 && end >= 278;
            if end < 340 {
                x = end;
                break;
            }
            self.start += if short { 1360 } else { 1364 };
            y += 1;
            x = 0;
            if y == 262 {
                frame += 1;
                y = 0;
                self.interrupts.set_nmi_flag(false)
            }
            self.blank = y >= 225;
        }
        let c = self.counter_mut();
        (c.frame, c.y, c.x) = (frame, y, x);
    }
    pub fn begin_lines(&mut self) -> bool {
        std::mem::take(&mut self.reload)
    }
    pub fn next_line(&mut self) -> bool {
        std::mem::take(&mut self.line_due)
    }
    fn seed_sample(&mut self) -> [u8; 2] {
        let mut sample = [self.beam.x as u8, self.beam.y as u8];
        if self.high_sample {
            sample[0] = self.last_sample & 254 | (self.beam.x >> 8) as u8;
            sample[1] = self.last_sample & 254 | (self.beam.y >> 8) as u8;
        }
        self.high_sample = !self.high_sample;
        self.last_sample = sample[1];
        sample
    }
}
impl Timing for Clock {
    fn now(&self) -> u64 {
        self.ticks
    }
    fn elapse(&mut self, n: u64) {
        self.ticks += n
    }
    fn counter(&self) -> &Counter {
        &self.beam
    }
    fn counter_mut(&mut self) -> &mut Counter {
        &mut self.beam
    }
}
impl Interrupt for Clock {
    fn interrupt(&self) -> &InterruptCtrl {
        &self.interrupts
    }
    fn interrupt_mut(&mut self) -> &mut InterruptCtrl {
        &mut self.interrupts
    }
}
pub struct Devices {
    pub clock: Clock,
    pub video: Video,
    sound: Spc,
    pub(crate) music: music::Music,
    rom: std::sync::Arc<crate::assets::Catalog>,
    save: Box<[u8]>,
    pub(crate) memory: State,
    effects: LineEffects,
    /// Whether drawing goes on that saves two ticks when an interrupt begins.
    pub fast_work: bool,
    draw_time: u64,
    rom_cost: u64,
    auto_poll: bool,
    buttons: u16,
    sampled: u16,
    busy_until: u64,
    /// The time to go back to, while drawing that takes no time.
    frozen: Option<u64>,
}
impl Devices {
    pub fn new(rom: std::sync::Arc<crate::assets::Catalog>, save: Option<&[u8]>) -> Self {
        let mut sound = Spc::default();
        sound.reset();
        Self {
            // Power-up delay and the two reset vector bytes.
            clock: Clock {
                ticks: 186,
                ..Default::default()
            },
            video: Video::default(),
            sound,
            music: Default::default(),
            rom,
            save: save
                .map_or_else(|| vec![0; crate::state::save::SIZE], |data| data.to_vec())
                .into_boxed_slice(),
            memory: State::default(),
            effects: Default::default(),
            fast_work: false,
            draw_time: 0,
            rom_cost: 8,
            auto_poll: false,
            buttons: 0,
            sampled: 0,
            busy_until: 0,
            frozen: None,
        }
    }
    /// Let the picture and the sound catch up with the clock.
    pub(crate) fn sync(&mut self) {
        loop {
            let now = self.now();
            self.tick();
            self.tick_events();
            if self.now() == now {
                break;
            }
        }
    }
    pub fn tick(&mut self) {
        self.tick_video();
        self.sound.tick(&mut self.clock)
    }
    pub fn now(&self) -> u64 {
        self.clock.ticks
    }
    pub fn elapse(&mut self, n: u64) {
        self.clock.ticks += n
    }
    /// Stop the clock, or let it go on from where it stopped. Settings and
    /// transfers still work, but video, sound and line tables stand still.
    pub fn freeze(&mut self, on: bool) {
        if on {
            self.frozen = Some(self.clock.ticks)
        } else if let Some(ticks) = self.frozen.take() {
            self.clock.ticks = ticks
        }
    }
    /// Account for setup time without programming a graphics controller.
    pub fn graphics_cost(&mut self, steps: u64) {
        self.elapse(steps * 6);
        self.tick_video();
    }
    pub fn upload(&mut self, target: crate::devices::picture::Target, data: &[u8]) {
        self.video.upload(target, data)
    }
    pub fn blit(
        &mut self,
        target: crate::devices::picture::Target,
        source: Source,
        size: u16,
        fill: bool,
        steps: u64,
    ) {
        self.graphics_cost(steps);
        let len = if size == 0 { 65536 } else { size as usize };
        let get = |i: usize| match source {
            Source::Table(b) => self.memory.tables.byte(b, i as u32),
            // A transfer stays within a bank.
            Source::Asset(a) => {
                let a = self.assets().link(a);
                let low = (a as u16).wrapping_add(i as u16);
                self.asset(Place::linked((a >> 16) as u8, low))
            }
        };
        let data = if fill {
            vec![get(0); len]
        } else {
            (0..len).map(get).collect::<Vec<_>>()
        };
        self.upload(target, &data);
        self.draw_cost(len)
    }
    pub fn fetch_glyph(&mut self, dest: u16, table: Buffer) {
        self.graphics_cost(9);
        let data = self.video.glyph(dest);
        let mut cells = self.memory.tables.cells_mut(table.table);
        for (i, v) in data.into_iter().enumerate() {
            cells.access(table.index(i as u32), false, Some(v as u16));
        }
        self.draw_cost(16)
    }
    fn draw_cost(&mut self, len: usize) {
        if !self.frozen() {
            self.draw_time += 8 * len as u64 + 24
        }
    }
    /// The whole map of a scene, for a wide picture. Without one there is
    /// nothing to show at the sides.
    pub fn place_pointer(&mut self, x: i32) {
        self.video.place_pointer(x)
    }
    /// Whether a wide picture shows more of the scene at its sides.
    pub fn sides_visible(&mut self) -> bool {
        self.video.map().as_ref().is_some_and(|m| !m.covered)
    }
    pub fn show_map(&mut self, map: Option<Map>) {
        *self.video.map() = map
    }
    /// The part of that map to change with the camera or the sprites.
    pub fn change_map(&mut self, change: impl FnOnce(&mut Map)) {
        if let Some(map) = self.video.map() {
            change(map)
        }
    }
    pub fn interrupt_mut(&mut self) -> &mut InterruptCtrl {
        &mut self.clock.interrupts
    }
    pub fn backup(&self) -> Vec<u8> {
        self.save.to_vec()
    }
    pub fn save_byte(&mut self, offset: usize) -> u8 {
        self.clock.ticks += 8;
        self.save[offset]
    }
    pub fn put_save_byte(&mut self, offset: usize, v: u8) {
        self.clock.ticks += 8;
        self.save[offset] = v
    }
    pub fn seed_sample(&mut self) -> [u8; 2] {
        self.setting_time(1);
        self.clock.seed_sample()
    }
    pub fn reset_seed_sample(&mut self) {
        self.setting_time(1);
        self.clock.high_sample = false;
    }
    pub fn frame_number(&self) -> u64 {
        self.clock.beam.frame
    }
    pub fn style_sprites(&mut self, styles: &[u32; 128]) {
        self.video.style_sprites(styles)
    }
    pub fn lit(&self, check_pixels: bool) -> bool {
        if check_pixels {
            crate::render::raster::visible(self.video.picture())
        } else {
            self.video.picture().lit()
        }
    }
    pub fn picture(&self) -> &Picture {
        self.video.picture()
    }
    pub fn mixed_audio(&mut self) -> &meru_interface::AudioBuffer {
        self.music.mix(&mut self.sound.dsp.audio_buffer.samples);
        self.sound.audio_buffer()
    }
    pub fn sound_mut(&mut self) -> &mut Spc {
        &mut self.sound
    }
    pub fn set_buttons(&mut self, buttons: u16) {
        self.buttons = buttons
    }
    /// Read or write a byte of the state, and let the time for that pass.
    pub(crate) fn byte_time(&mut self, access: impl FnOnce(&mut State) -> u8) -> u8 {
        self.clock.ticks += 8;
        access(&mut self.memory)
    }
    /// The same for a word, which takes twice as long.
    pub(crate) fn word_time(&mut self, access: impl FnOnce(&mut State) -> u16) -> u16 {
        self.clock.ticks += 16;
        access(&mut self.memory)
    }
    /// The state, without any time passing.
    pub(crate) fn state(&mut self) -> &mut State {
        &mut self.memory
    }
    /// Whether an interrupt begins each frame, and whether to read the buttons.
    pub fn frame_events(&mut self, interrupts: bool, buttons: bool) {
        self.setting_time(1);
        self.auto_poll = buttons;
        self.clock.interrupts.set_nmi_enable(interrupts)
    }
    pub fn enable_fast_assets(&mut self) {
        self.setting_time(1);
        self.rom_cost = 6
    }
    /// Choose the row effects to use, a bit for each.
    pub fn set_line_channels(&mut self, channels: u8) {
        self.setting_time(1);
        self.effects.enabled = channels
    }
    pub fn buttons_busy(&mut self) -> bool {
        self.setting_time(1);
        self.clock.ticks < self.busy_until
    }
    /// Whether the picture is complete and the next has not begun.
    pub fn between_pictures(&mut self) -> bool {
        self.setting_time(1);
        self.clock.blank
    }
    pub fn sampled_buttons(&mut self) -> u16 {
        self.setting_time(2);
        self.sampled
    }
    pub fn send_port(&mut self, port: u8, v: u8) {
        self.setting_time(1);
        self.sound.write_port(port, v, self.clock.ticks)
    }
    pub fn receive_port(&mut self, port: u8) -> u8 {
        self.setting_time(1);
        self.sound.read_port(port, self.clock.ticks)
    }
    /// A byte or word of a table.
    pub(crate) fn table(&mut self, b: Buffer, i: u32, word: bool, write: Option<u16>) -> u16 {
        let i = b.index(i);
        let access = |s: &mut State| {
            let (table, i) = b.table.neighbor(i).unwrap_or((b.table, i));
            let value = s.tables.cells_mut(table).access(i, word, write);
            value.or(write).unwrap_or(0)
        };
        if word {
            self.word_time(access)
        } else {
            self.byte_time(|s| access(s) as u8) as u16
        }
    }
    pub(crate) fn line_effect(&mut self, slot: usize, effect: Effect, source: Source) {
        self.effects.tables[slot] = Some((effect, source));
        self.clock.ticks += 30;
        self.tick_video();
        self.scanline();
    }
    /// The state as it is saved. The checksum at the start is made later.
    pub(crate) fn save_image(&mut self) -> [u8; PAYLOAD] {
        let mut slot = Slot::empty();
        self.memory.exchange(&mut slot);
        let image = slot.image();
        self.clock.ticks += 8 * (PAYLOAD as u64 - 2);
        image
    }
    pub(crate) fn load_image(&mut self, image: &[u8; PAYLOAD]) {
        self.memory.exchange(&mut Slot::load(image));
        self.clock.ticks += 8 * PAYLOAD as u64
    }
    pub fn tick_events(&mut self) {
        if std::mem::take(&mut self.clock.poll) && self.auto_poll {
            self.sampled = self.buttons;
            self.busy_until = self.clock.ticks + 4224;
        }
        self.scanline();
        if self.draw_time != 0 {
            self.clock.ticks += 8 - self.clock.ticks % 8;
            let mut left = std::mem::take(&mut self.draw_time);
            while left > 0 {
                let n = left.min(256);
                self.clock.ticks += n;
                left -= n;
                self.tick_video();
                self.scanline();
                self.sound.tick(&mut self.clock)
            }
        }
    }
    /// A byte of the assets, without any time passing.
    pub(crate) fn asset(&self, place: Place) -> u8 {
        self.assets().at(place)[0]
    }
    fn assets(&self) -> crate::assets::Assets<'_> {
        crate::assets::Assets(&self.rom)
    }
    /// A byte of the assets, and the time it takes. Some references go to
    /// banks below 128, which have the same data but are always slow.
    pub(crate) fn data(&mut self, a: Place) -> u8 {
        // One film looks for colors past the end of a bank, where it is slow.
        let link = self.assets().link(a);
        let slow = link < 0x800000 || link & 0x8000 == 0;
        self.clock.ticks += if slow { 8 } else { self.rom_cost };
        self.asset(a)
    }
    pub(crate) fn frozen(&self) -> bool {
        self.frozen.is_some()
    }
    /// Let the time pass that the original takes for some settings.
    pub(crate) fn setting_time(&mut self, count: u64) {
        for _ in 0..count {
            self.clock.ticks += 6;
            self.tick_video();
            self.scanline()
        }
    }
    pub(crate) fn set(&mut self, setting: Setting, value: u16) {
        self.setting_time(setting.bytes());
        self.video.settings().change(setting, value)
    }
}
