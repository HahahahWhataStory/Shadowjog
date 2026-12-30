//! The Matrix: a maze of nodes the decker walks through, attacking intrusion
//! countermeasures (IC) and collecting what the nodes hold. The service `Matrix` asks
//! for it and the main loop runs it between two scenes.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::devices::settings::{Axis, Setting::*};
use crate::state::tables::*;
use crate::state::{Byte, Field, Maze};

const PLACE: [fn(u32) -> Maze; 2] = [Maze::PlaceX, Maze::PlaceY];
const STEP: [fn(u32) -> Maze; 2] = [Maze::StepX, Maze::StepY];
const CAMERA: [Maze; 2] = [Maze::CameraX(0), Maze::CameraY(0)];
const NODE: [fn(u32) -> Maze; 2] = [Maze::NodeX, Maze::NodeY];
/// Handles of the objects are even. The first one is the player.
const OBJECTS: u32 = 0x42;
/// Mazes are 32 cells wide, two bytes each.
const MAZE: Buffer = MAZES;

mod message {
    use crate::assets::Asset;

    pub const HIT: Asset = Asset::MatrixHit;
    pub const ATTACK: Asset = Asset::MatrixAttack;
    pub const SUCCESS: Asset = Asset::MatrixSuccess;
    pub const FAILURE: Asset = Asset::MatrixFailure;
    pub const LEAVING: Asset = Asset::MatrixLeaving;
    pub const START: Asset = Asset::MatrixStart;
    pub const TRANSFER: Asset = Asset::MatrixTransfer;
    pub const PHONE_NUMBER: Asset = Asset::MatrixPhoneNumber;
    pub const CHANGED: Asset = Asset::MatrixChanged;
    pub const DATA: Asset = Asset::MatrixData;
    pub const DESTROYED: Asset = Asset::MatrixDestroyed;
    pub const OPENED: Asset = Asset::MatrixOpened;
    pub const PASSWORD: Asset = Asset::MatrixPassword;
    pub const FULL: Asset = Asset::MatrixFull;
}

/// A message, from some letter on.
#[derive(Clone, Copy)]
pub(crate) enum Message {
    Asset(Place),
    /// The one with a number in it, in FOUND_MESSAGE.
    Found(u32),
}
impl From<Asset> for Message {
    fn from(asset: Asset) -> Self {
        Self::Asset(asset.into())
    }
}
/// Cells for the map, waiting to be sent.
pub(crate) struct Transfer {
    size: u16,
    source: Buffer,
    dest: u16,
}

impl Game<'_> {
    fn table(&self, table: Asset, index: u16) -> u16 {
        self.rom.u16(table + index as usize)
    }

    pub(crate) fn matrix(&mut self) -> Result {
        self.mark("Matrix");
        self.reset_maze();
        self.clear_stage()?;
        self.play_music(8)?;
        self.devices.state().queue.clear();
        self.devices.elapse(16);
        self.set(Maze::Queued(0), 0);
        self.set_stage(Asset::MatrixStage)?;
        self.unpack(Asset::Font, MAZE_FONT, None)?;
        self.unpack(Asset::MatrixPanel, MAZES, None)?;
        self.draw_maze(0, 0x2400)?;
        self.unpack(Asset::Mazes, MAZES, None)?;
        self.unpack(Asset::LastMaze, MAZES.at(0x8000), None)?;
        let maze = self.byte(Byte::MazeNumber) as u16;
        let map = maze << 11;
        self.set(Maze::Map(0), map);
        self.draw_maze(map, 0x2000)?;
        self.clear_messages();
        let kind = self.byte(Byte::MazeKind) as u16;
        self.queue_greeting(kind);
        self.start_interrupts();
        self.fade_stage(true)?;
        loop {
            self.stage_frame()?;
            if !self.write_messages()? {
                break;
            }
        }
        for (p, source) in [
            (Maze::Health(0), Byte::DeckerHealth),
            (Maze::StorageSize(0), Byte::DeckerStorage),
        ] {
            let v = self.byte(source) as u16;
            self.set(p, v)
        }
        for p in [
            Maze::HealthShown(0),
            Maze::StorageShown(0),
            Maze::Storage(0),
            Maze::Taken(0),
            Maze::NodesOpen(0),
            Maze::Changed(0),
        ] {
            self.set(p, 0)
        }
        // Without a kind there was only an error message.
        if kind != 0 {
            self.walk_maze()?
        }
        self.fade_stage(false)?;
        let health = self.low(Maze::Health(0));
        self.set_byte(Byte::DeckerHealth, health);
        let taken = self.low(Maze::Taken(0));
        self.set_high(Field::MatrixNodes(0), taken);
        let changed = self.low(Maze::Changed(0));
        self.set_low(Field::MatrixNodes(0), changed);
        self.leave_stage();
        Ok(())
    }
    fn walk_maze(&mut self) -> Result {
        // Flash to white, and back below.
        self.devices.set(BlendSource, 0);
        self.devices.set(BlendMode, 0x3f);
        for v in 0..32 {
            self.stage_frame()?;
            self.devices.set(BlendColor, v | 0xe0)
        }
        for i in (0..OBJECTS).step_by(2) {
            self.set(Maze::Kind(i), 0);
            self.set(Maze::Flags(i), 0x8000);
            for p in STEP {
                self.set(p(i), 0)
            }
        }
        self.enter_maze()?;
        let known = [Byte::KnownNodes, Byte::MazeNumber].map(|b| self.byte(b));
        let known = u16::from_le_bytes(known);
        self.open_nodes(known)?;
        self.follow_decker();
        self.draw_objects()?;
        self.devices.set(MainLayers, 0x13);
        for v in (0..32).rev() {
            self.stage_frame()?;
            self.devices.set(BlendColor, v | 0xe0)
        }
        self.settings(&[
            (SubLayers, 4),
            (MainLayers, 0x33),
            (BlendMode, 0x33),
            (BlendSource, 2),
            (BlendColor, 0xe0),
        ]);
        loop {
            self.stage_frame()?;
            self.controller_edges()?;
            self.gauges()?;
            self.write_messages()?;
            self.follow_decker();
            self.move_decker()?;
            self.attack()?;
            self.take()?;
            self.settle_objects()?;
            self.draw_objects()?;
            if self.get(Field::Pressed(0)) & 0x40 != 0 || self.get(Maze::HealthShown(0)) == 0 {
                break;
            }
        }
        self.queue_message(message::LEAVING);
        for p in PLACE {
            self.set(p(0), 0x8000)
        }
        for _ in 0..60 {
            self.stage_frame()?;
            self.gauges()?;
            self.write_messages()?;
            self.settle_objects()?;
            self.draw_objects()?
        }
        Ok(())
    }
    fn enter_maze(&mut self) -> Result {
        self.devices.line_effect(
            6,
            crate::devices::line_effects::Effect::MessageMap,
            Source::Asset(Asset::MessageLines.into()),
        );
        self.devices.line_effect(
            5,
            crate::devices::line_effects::Effect::MessageScroll,
            Source::Table(MAZE_LINES),
        );
        // Lines and scroll positions of the gauges and the messages.
        for (i, v) in [6, 0, 0, 0x44, 0, 0, 0x7f, 0, 0, 0].into_iter().enumerate() {
            MAZE_LINES.set(self, i as u32, v)
        }
        self.devices.set_line_channels(0x60);
        for (p, v) in [
            (CAMERA[1], 0),
            (CAMERA[0], 0),
            (Maze::Wait(0), 1),
            (Maze::Pace(0), 1),
            (Maze::Doing(0), 2),
            (Maze::Kind(0), 1),
            (Maze::Poses(0), self.rom.link(Asset::DeckerPoses) as u16),
            (Maze::Pose(0), 0),
            (Maze::Timer(0), 1),
            (Maze::Period(0), 8),
            (Maze::Facing(0), 4),
            (STEP[0](0), 0),
            (STEP[1](0), 0),
        ] {
            self.set(p, v)
        }
        // Find the entrance.
        let map = self.get(Maze::Map(0)) as u32;
        let mut cell = 0;
        while cell < 0x400 && MAZE.word(self, map + 2 * cell) & 0x3ff != 0x59 {
            self.drawing_time(150)?;
            cell += 1
        }
        self.set(PLACE[1](0), (cell / 32 * 16) as u16);
        self.set(PLACE[0](0), (cell % 32 * 16) as u16);
        self.set(Maze::Patch(0), 0);
        self.clear_messages();
        self.set(Maze::LinesMost(0), 9);
        self.set(Maze::TextSpeed(0), 0x20);
        self.queue_message(message::START);
        for i in (0..16).step_by(2) {
            let v = self.data16(Asset::MatrixFound + i);
            FOUND_MESSAGE.set_word(self, i, v)
        }
        self.stage_frame()?;
        self.fill_tiles(0x800, 0x800, Asset::BlankMessage)?;
        self.gauges()
    }
    /// Draw a maze of 32 by 32 cells and note its data nodes.
    fn draw_maze(&mut self, map: u16, dest: u16) -> Result {
        for i in (0..14).step_by(2) {
            for p in NODE {
                self.set(p(i), 0xffff)
            }
        }
        for i in 0..0x400 {
            self.devices.graphics_cost(2);
            let tile = MAZE.word(self, map.wrapping_add(2 * i) as u32);
            self.devices.graphics_cost(2);
            crate::devices::video::tiles(
                &mut self.devices,
                dest + i,
                &screen_tile(tile).to_le_bytes(),
            );
            let node = tile & 0x3ff;
            if (0x21..0x28).contains(&node) {
                let node = 2 * (node - 0x21) as u32;
                self.set(NODE[0](node), i % 32);
                self.set(NODE[1](node), i / 32)
            }
            self.drawing_time(950)?
        }
        Ok(())
    }

    /// Offset of the map cell an object is on, or one near it.
    fn cell(&mut self, object: u32, offset: u16) -> u32 {
        let [x, y] = PLACE.map(|p| self.get(p(object)).wrapping_add(8) >> 4);
        let cell = (y << 5 | x) << 1;
        cell.wrapping_add(self.get(Maze::Map(0)))
            .wrapping_add(offset) as u32
    }
    fn look(&mut self, offset: u16) -> u16 {
        let cell = self.cell(0, offset);
        MAZE.word(self, cell) & 0x3ff
    }
    fn aligned(&mut self) -> bool {
        PLACE.iter().all(|p| self.get(p(0)) & 15 == 0)
    }
    /// Change a cell on the screen as well.
    fn send_cell(&mut self, object: u32, offset: u16, tile: u16) {
        let patch = (self.get(Maze::Patch(0)) + 2) % 0x40;
        self.set(Maze::Patch(0), patch);
        PATCHES.set_word(self, patch as u32, screen_tile(tile));
        let [x, y] = PLACE.map(|p| self.get(p(object)).wrapping_add(8) >> 4);
        let dest = (y << 5 | x | 0x2000).wrapping_add(offset);
        self.queue(2, PATCHES.at(patch as u32), dest);
        self.set(Maze::Queued(0), 1)
    }
    fn queue(&mut self, size: u16, source: Buffer, dest: u16) {
        let transfer = Transfer { size, source, dest };
        let state = self.devices.state();
        if state.queue.is_empty() {
            // See `leave_stage`. This is the place of the next player's actor.
            state.fields.actors[43].repeat = size
        }
        state.queue.push(transfer);
        // Five words, and the length of the queue twice.
        self.devices.elapse(7 * 16)
    }
    /// Change the node ahead of the player.
    fn change_node(&mut self, facing: u16, tile: u16) {
        let offset = self.table(Asset::AheadInMaze, facing);
        let cell = self.cell(0, offset);
        MAZE.set_word(self, cell, tile);
        let offset = self.table(Asset::AheadOnScreen, facing);
        self.send_cell(0, offset, tile | 0x1000)
    }

    fn matrix_sound(&mut self, sound: u8) -> Result {
        self.sound_command(15, 15)?;
        self.sound_command(7, 0xff00 | sound as u16)
    }
    fn hurt_decker(&mut self, loss: u16) {
        if self.debug.invincible {
            return;
        }
        let left = self.get(Maze::Health(0)).saturating_sub(loss);
        self.set(Maze::Health(0), left)
    }
    /// Kind 2 clears a cell, 3 and 4 open a line.
    fn add_object(&mut self, x: u16, y: u16, kind: u16) -> Result {
        let free = (0..OBJECTS)
            .step_by(2)
            .find(|&i| self.get(Maze::Kind(i)) == 0);
        let Some(i) = free else { return Ok(()) };
        for (p, v) in [
            (PLACE[0](i), x),
            (PLACE[1](i), y),
            (Maze::Kind(i), kind),
            (Maze::Poses(i), self.rom.link(Asset::NodePoses) as u16),
            (Maze::Pose(i), 0),
            (Maze::Period(i), 6),
            (Maze::Timer(i), 1),
        ] {
            self.set(p, v)
        }
        let flags = self.get(Maze::Flags(i));
        self.set(Maze::Flags(i), flags | 1);
        self.drawing_time(1000)?;
        self.matrix_sound(5)
    }
    /// Cells change when their object appears, and are sent to the
    /// screen when it is done.
    fn settle_objects(&mut self) -> Result {
        for i in (0..OBJECTS).step_by(2) {
            let kind = self.get(Maze::Kind(i));
            if !(2..5).contains(&kind) {
                continue;
            }
            let tile = self.table(Asset::OpenNodes, 2 * kind);
            let cell = self.cell(i, 0);
            MAZE.set_word(self, cell, tile);
            self.drawing_time(900)?;
            if self.get(Maze::Flags(i)) & 1 == 0 {
                self.set(Maze::Kind(i), 0);
                self.send_cell(i, 0, tile)
            }
        }
        self.drawing_time(1500)
    }
    fn draw_objects(&mut self) -> Result {
        for i in (0..32).step_by(2) {
            STAGE_SPRITES_HIGH.set_word(self, i, 0)
        }
        let mut sprite = 0;
        for i in (0..OBJECTS).step_by(2) {
            if self.get(Maze::Kind(i)) != 0 {
                sprite = self.draw_object(i, sprite)?
            }
        }
        self.set(Field::Local9(0), sprite as u16);
        self.hide_sprites(sprite);
        self.drawing_time(17000)
    }
    fn draw_object(&mut self, i: u32, sprite: u32) -> Result<u32> {
        let [x, y] = [0, 1].map(|k| {
            let step = self.get(STEP[k](i));
            self.add(PLACE[k](i), step)
        });
        let flags = self.get(Maze::Flags(i)) | 1;
        self.set(Maze::Flags(i), flags);
        self.drawing_time(2800)?;
        if flags & 0x8000 == 0 {
            return Ok(sprite);
        }
        let x = x.wrapping_sub(self.get(CAMERA[0]));
        let y = y.wrapping_sub(self.get(CAMERA[1])).wrapping_sub(1);
        let time = self.get(Maze::Timer(i)).wrapping_sub(1);
        self.set(Maze::Timer(i), time);
        if time == 0 {
            let period = self.get(Maze::Period(i));
            self.set(Maze::Timer(i), period);
            let poses = Asset::StageData + self.get(Maze::Poses(i)) as u32;
            let mut pose = self.get(Maze::Pose(i));
            loop {
                let tile = self.data16(poses + pose as u32);
                if tile < 0xfffe {
                    self.set(Maze::Tile(i), tile);
                    self.set(Maze::Pose(i), pose + 2);
                    break;
                }
                // The end: stop there, or begin again.
                self.set(Maze::Flags(i), flags & !1);
                if tile == 0xfffe {
                    return Ok(sprite);
                }
                pose = 0
            }
        }
        if (0xf8..0xfff8).contains(&x) || (0xd8..0xfff8).contains(&y) {
            return Ok(sprite);
        }
        let tile = self.get(Maze::Tile(i));
        for (i, v) in [x, y, tile].into_iter().enumerate() {
            STAGE_SPRITES.set_word(self, sprite + i as u32, v)
        }
        if x >= 0x8000 {
            // The original only ever marks the first group of sprites.
            let bit = self.data8(Asset::SpriteBits + ((sprite / 4) & 3)) as u16;
            let high = STAGE_SPRITES_HIGH.word(self, 0);
            STAGE_SPRITES_HIGH.set_word(self, 0, high | bit)
        }
        Ok(sprite + 4)
    }
    /// Keep the player near the middle of the picture.
    fn follow_decker(&mut self) {
        for (place, camera) in PLACE.into_iter().zip(CAMERA) {
            let at = self.get(place(0)).wrapping_sub(self.get(camera));
            let step = if at < 0x60 {
                at.wrapping_sub(0x60)
            } else {
                at.saturating_sub(0x91)
            };
            self.add(camera, step);
        }
    }

    /// Both gauges move by one towards their values.
    fn gauges(&mut self) -> Result {
        for (shown, real) in [
            (Maze::StorageShown(0), Maze::Storage(0)),
            (Maze::HealthShown(0), Maze::Health(0)),
        ] {
            let (old, new) = (self.get(shown), self.get(real));
            let v = match old.cmp(&new) {
                std::cmp::Ordering::Less => old + 1,
                std::cmp::Ordering::Equal => continue,
                std::cmp::Ordering::Greater => old - 1,
            };
            self.set(shown, v)
        }
        let health = self.get(Maze::HealthShown(0)) / 2;
        self.gauge(health, 100, HEALTH_GAUGE, 0xec1)?;
        let storage = self.get(Maze::StorageShown(0));
        self.gauge(storage, 64, STORAGE_GAUGE, 0xf01)
    }
    /// A bar between two ends, in eighths of a cell.
    fn gauge(&mut self, value: u16, most: u16, gauge: Buffer, dest: u16) -> Result {
        GAUGE_SIZE.set_word(self, 0, most);
        let cells = most / 8;
        let part = 2 + 2 * (!value & 7) as u32;
        let [full, empty, part, end] = [0, 0x10, part, 0x12].map(|i| GAUGE_TILES.word(self, i));
        gauge.set_word(self, 0, end);
        for i in 0..cells {
            let tile = match i.cmp(&(value / 8)) {
                std::cmp::Ordering::Less => full,
                std::cmp::Ordering::Equal => part,
                std::cmp::Ordering::Greater => empty,
            };
            gauge.set_word(self, 2 + 2 * i as u32, tile)
        }
        gauge.set_word(self, 2 + 2 * cells as u32, end | 0x4000);
        self.queue(2 * (cells + 2), gauge, dest);
        self.add(Maze::Queued(0), 1);
        self.drawing_time(2500)
    }

    fn clear_messages(&mut self) {
        for (p, v) in [
            (Maze::TextAt(0), 0x802),
            (Maze::TextWasAt(0), 0x802),
            (Maze::Lines(0), 0),
            (Maze::TextScroll(0), 0),
            (Maze::TextStyle(0), 0),
            (Maze::TextLength(0), 0),
            (Maze::SlowGlow(0), 0),
            (Maze::FastGlow(0), 0),
            (Maze::MessagesRead(0), 0),
            (Maze::MessagesEnd(0), 0),
            (Maze::Reading(0), 0),
            (Maze::TextSpeed(0), 0x10),
            (Maze::LinesMost(0), 0x18),
        ] {
            self.set(p, v)
        }
    }
    fn queue_message(&mut self, message: impl Into<Message>) {
        let end = self.get(Maze::MessagesEnd(0));
        self.devices.state().messages[end as usize / 4] = message.into();
        self.devices.elapse(32);
        self.set(Maze::MessagesEnd(0), (end + 4) % 32)
    }
    /// Every kind of connection has messages of its own.
    fn queue_greeting(&mut self, kind: u16) {
        let list = Asset::StageData + self.table(Asset::Greetings, 2 * kind) as u32;
        for i in 0..self.data8(list) as u32 {
            // Like the original, take a byte too many.
            let [low, bank] = [1, 3].map(|k| self.data16(list + k + 3 * i));
            self.queue_message(Message::Asset(Place::linked(bank as u8, low)))
        }
    }
    fn message_byte(&mut self) -> u8 {
        self.devices.elapse(24);
        match self.devices.state().message {
            Message::Asset(place) => self.data8(place),
            Message::Found(i) => FOUND_MESSAGE.get(self, i),
        }
    }
    /// Go on to the next letter.
    fn advance_message(&mut self) {
        self.devices.elapse(32);
        match &mut self.devices.state().message {
            Message::Asset(place) => *place += 1,
            Message::Found(i) => *i += 1,
        }
    }
    /// Write some letters. False when there is nothing left to write.
    fn write_messages(&mut self) -> Result<bool> {
        self.drawing_time(300)?;
        if self.get(Maze::Reading(0)) == 0 {
            let next = self.get(Maze::MessagesRead(0));
            if next != self.get(Maze::MessagesEnd(0)) {
                let state = self.devices.state();
                state.message = state.messages[next as usize / 4];
                self.devices.elapse(64);
                self.set(Maze::MessagesRead(0), (next + 4) % 32);
                self.set(Maze::TextWait(0), 1)
            }
            self.set(Maze::Reading(0), 1)
        }
        let wait = self.get(Maze::TextWait(0)).wrapping_sub(1);
        self.set(Maze::TextWait(0), wait);
        if wait != 0 {
            return Ok(true);
        }
        self.set(Maze::TextWait(0), 1);
        let start = self.get(Maze::TextAt(0));
        let mut length = 0;
        let mut left = self.get(Maze::TextSpeed(0));
        loop {
            let c = self.message_byte() as u16;
            if c == 0 {
                self.set(Maze::Reading(0), 0);
                self.set(Maze::TextLength(0), 2 * length);
                return Ok(self.get(Maze::MessagesEnd(0)) != self.get(Maze::MessagesRead(0)));
            }
            self.advance_message();
            match c {
                1..=3 => {
                    self.set(Maze::TextStyle(0), (c - 1) << 10);
                    continue;
                }
                4 => {
                    // The next line, scrolling at the bottom.
                    let at = self.get(Maze::TextAt(0));
                    self.set(Maze::TextAt(0), at.wrapping_add(32) & 0x3e0 | 0x802);
                    let most = self.get(Maze::LinesMost(0));
                    let line = self.get(Maze::Lines(0)) + 1;
                    self.set(Maze::Lines(0), line.min(most));
                    if line >= most {
                        self.add(Maze::TextScroll(0), 8);
                    }
                    self.set(Maze::TextWait(0), 3);
                    break;
                }
                5 => {
                    let wait = self.message_byte() as u16;
                    self.advance_message();
                    self.set(Maze::TextWait(0), wait);
                    break;
                }
                6 => {
                    self.add(Maze::TextAt(0), 0xffff);
                    break;
                }
                7..=31 => return Err(format!("unknown code {c} in a Matrix message")),
                _ => {
                    let tile = MAZE_FONT.word(self, 2 * (c as u32 - 32));
                    let style = self.get(Maze::TextStyle(0));
                    LETTERS.set_word(self, 2 * length as u32, tile | 0x2000 | style);
                    length += 1;
                    self.add(Maze::TextAt(0), 1);
                    left -= 1;
                    self.drawing_time(300)?;
                    if left == 0 {
                        break;
                    }
                }
            }
        }
        self.set(Maze::TextLength(0), 2 * length);
        if length > 0 {
            self.queue(2 * length, LETTERS, start);
            self.add(Maze::Queued(0), 1);
        }
        Ok(true)
    }

    /// What the player is doing.
    fn move_decker(&mut self) -> Result {
        self.drawing_time(300)?;
        if self.add(Maze::Wait(0), 0xffff) != 0 {
            return Ok(());
        }
        let pace = self.get(Maze::Pace(0));
        self.set(Maze::Wait(0), pace);
        match self.get(Maze::Doing(0)) {
            2 => self.walk_decker(),
            4 => {
                self.follow_line();
                Ok(())
            }
            state @ (6 | 8) => {
                // Turn by 45 degrees.
                let facing = self.get(Maze::Facing(0));
                if facing == self.get(Maze::TurnTo(0)) {
                    self.set(Maze::Doing(0), 2);
                    self.set(Maze::Pace(0), 1)
                } else {
                    let step = if state == 6 { 2 } else { 14 };
                    self.set(Maze::Facing(0), (facing + step) & 15);
                    self.stand()
                }
                Ok(())
            }
            10 => {
                // Blink after a hit.
                self.stand();
                if self.low(Field::FrameNumber(0)) & 1 != 0 {
                    return Ok(());
                }
                let flags = self.get(Maze::Flags(0));
                if self.add(Maze::Blinks(0), 0xffff) < 0x8000 {
                    self.set(Maze::Flags(0), flags ^ 0x8000)
                } else {
                    self.set(Maze::Doing(0), 2);
                    self.set(Maze::Flags(0), flags | 0x8000);
                    self.set(Maze::Pace(0), 1)
                }
                Ok(())
            }
            state => Err(format!("unknown state {state} in the Matrix")),
        }
    }
    fn pose_decker(&mut self, poses: u16) {
        if self.get(Maze::Poses(0)) != poses {
            self.set(Maze::Poses(0), poses);
            self.set(Maze::Pose(0), 0);
            self.set(Maze::Timer(0), 1);
            let flags = self.get(Maze::Flags(0));
            self.set(Maze::Flags(0), flags | 1)
        }
    }
    fn stand(&mut self) {
        let facing = self.get(Maze::Facing(0));
        self.pose_decker(self.table(Asset::StandingPoses, facing))
    }
    /// Take the steps of two tables for a direction.
    fn step_decker(&mut self, tables: [Asset; 2], facing: u16) {
        for (p, table) in STEP.into_iter().zip(tables) {
            self.set(p(0), self.table(table, facing))
        }
    }
    fn stop_decker(&mut self) {
        for p in STEP {
            self.set(p(0), 0)
        }
    }
    fn walk_decker(&mut self) -> Result {
        if !self.aligned() {
            return Ok(());
        }
        self.warn()?;
        let way = match self.get(Field::Held(0)) >> 8 & 15 {
            1 => 4,
            2 => 12,
            4 => 8,
            8 => 0,
            _ => return self.stay(),
        };
        let facing = self.get(Maze::Facing(0));
        if way != facing {
            self.stop_decker();
            self.set(Maze::Pace(0), 5);
            self.set(Maze::TurnTo(0), way);
            let left = way.wrapping_sub(facing) & 15 >= 8;
            self.set(Maze::Doing(0), if left { 8 } else { 6 });
            return self.touch();
        }
        let cell = self.look(self.table(Asset::AheadInMaze, way));
        if matches!(cell, 0 | 0x58 | 0x10..0x50) {
            return self.stay();
        }
        self.set(Maze::Warned(0), 0);
        self.pose_decker(self.table(Asset::WalkingPoses, way));
        if matches!(cell, 1 | 2) {
            self.step_decker([Asset::LineStepX, Asset::LineStepY], way);
            self.set(Maze::Doing(0), 4);
            return Ok(());
        }
        self.step_decker([Asset::WalkStepX, Asset::WalkStepY], way);
        self.touch()
    }
    fn stay(&mut self) -> Result {
        self.stand();
        self.stop_decker();
        self.touch()
    }
    /// Slide along a line, around its corners.
    fn follow_line(&mut self) {
        if !self.aligned() {
            return;
        }
        let facing = self.get(Maze::Facing(0));
        let cell = self.look(0);
        let table = |g: &Self, i: usize| g.rom.u16(Asset::LineTurns + 16 * i + facing);
        if cell == table(self, 0) {
            return;
        }
        for i in [1, 2] {
            if cell == table(self, i) {
                let facing = table(self, i + 2);
                self.set(Maze::Facing(0), facing);
                self.step_decker([Asset::LineStepX, Asset::LineStepY], facing);
                self.pose_decker(self.table(Asset::WalkingPoses, facing));
                return;
            }
        }
        self.stop_decker();
        self.set(Maze::Doing(0), 2)
    }
    /// Walking into IC hurts and throws the player back.
    fn touch(&mut self) -> Result {
        let cell = self.look(0);
        if !(8..16).contains(&cell) {
            return Ok(());
        }
        self.set(Maze::Warned(0), 0);
        let loss = self.roll(self.table(Asset::NodeAttacks, 2 * (cell - 8)))? + 1;
        self.hurt_decker(loss);
        let facing = self.get(Maze::Facing(0));
        for (p, table) in PLACE.into_iter().zip([Asset::ThrowX, Asset::ThrowY]) {
            let back = self.table(table, facing);
            self.add(p(0), back);
        }
        for (p, v) in [
            (Maze::Wait(0), 1),
            (Maze::Pace(0), 1),
            (Maze::Doing(0), 10),
            (Maze::Blinks(0), 15),
        ] {
            self.set(p, v)
        }
        self.stop_decker();
        self.queue_message(message::HIT);
        self.matrix_sound(0x13)
    }
    /// Tell once how much IC is around the player.
    fn warn(&mut self) -> Result {
        let count = (0..16)
            .step_by(2)
            .filter(|&i| (8..16).contains(&self.look(self.table(Asset::WarnCells, i))))
            .count() as u16;
        self.drawing_time(1500)?;
        if count == 0 || self.get(Maze::Warned(0)) != 0 {
            return Ok(());
        }
        FOUND_MESSAGE.set_word(self, 8, count + 0x2030);
        self.queue_message(Message::Found(0));
        self.set(Maze::Warned(0), 1);
        self.sound_command(15, 15)?;
        self.sound_command(6, 0x7f7f)?;
        self.sound_command(5, (2 * count + 0x50) << 8 | 0x17)
    }

    /// The player stands still in the middle of a cell and has pressed a button.
    fn acts(&mut self, button: u16) -> bool {
        self.get(Maze::Doing(0)) == 2 && self.aligned() && self.get(Field::Pressed(0)) & button != 0
    }
    /// B attacks what is ahead.
    fn attack(&mut self) -> Result {
        if !self.acts(0x8000) {
            return Ok(());
        }
        let facing = self.get(Maze::Facing(0));
        let node = self.look(self.table(Asset::AheadInMaze, facing));
        match node {
            7 => self.hurt_decker(1),
            8..16 => {
                self.set(Maze::Enemy(0), node);
                self.queue_message(message::ATTACK);
                let skill = self.byte(Byte::DeckerSkill) as u16;
                if self.roll(7)? < skill {
                    let at = [0, 1].map(|i| {
                        let ahead = self.table([Asset::BesideLeft, Asset::BesideRight][i], facing);
                        self.get(PLACE[i](0)).wrapping_add(ahead)
                    });
                    self.add_object(at[0], at[1], 2)?;
                    self.queue_message(message::SUCCESS)
                } else {
                    let loss = self.roll(self.table(Asset::NodeAttacks, 2 * (node - 8)))? + 1;
                    self.hurt_decker(loss);
                    self.queue_message(message::FAILURE)
                }
            }
            0x10..0x18 | 0x40 => {
                let bit = self.table(Asset::NodeBits, 2 * (node - 16));
                let taken = self.get(Maze::Taken(0));
                self.set(Maze::Taken(0), taken | bit);
                self.change_node(facing, 0x41);
                self.queue_message(message::ATTACK);
                if self.clear_room()? > 0 {
                    self.queue_message(message::DESTROYED)
                }
            }
            0x20 if self.open_lines()? > 0 => {
                self.queue_message(message::ATTACK);
                self.queue_message(message::OPENED)
            }
            0x21..0x28 => {
                let bit = self.table(Asset::NodeBits, 2 * (node - 32));
                if self.get(Maze::NodesOpen(0)) & bit == 0 {
                    self.queue_message(message::PASSWORD)
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// A takes what is ahead.
    fn take(&mut self) -> Result {
        if !self.acts(0x80) {
            return Ok(());
        }
        let facing = self.get(Maze::Facing(0));
        let node = self.look(self.table(Asset::AheadInMaze, facing));
        let bit = |g: &Self, first: u16| g.table(Asset::NodeBits, 2 * (node - first));
        match node {
            0x20..0x28 if self.store(10) => self.queue_message(message::PHONE_NUMBER),
            0x10..0x18 => {
                let v = self.get(Maze::Taken(0)) | bit(self, 16);
                self.set(Maze::Taken(0), v);
                if self.store(node - 15) {
                    self.change_node(facing, 0x40);
                    self.queue_message(message::DATA)
                }
            }
            0x18..0x20 => {
                let v = self.get(Maze::Changed(0)) | bit(self, 24);
                self.set(Maze::Changed(0), v);
                if self.store(node - 23) {
                    if self.open_nodes(bit(self, 24))? > 0 {
                        self.queue_message(message::OPENED)
                    }
                    self.change_node(facing, 0x42);
                    self.queue_message(message::CHANGED)
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// False when the storage is full.
    fn store(&mut self, size: u16) -> bool {
        let used = size + self.get(Maze::Storage(0));
        if used >= self.get(Maze::StorageSize(0)).min(0x40) {
            self.queue_message(message::FULL);
            return false;
        }
        self.set(Maze::Storage(0), used);
        self.queue_message(message::TRANSFER);
        true
    }
    /// Open closed lines next to a cell. Returns how many.
    fn open_around(&mut self, x: u16, y: u16, cells: [u16; 4]) -> Result<u16> {
        let mut count = 0;
        for (i, cell) in cells.into_iter().enumerate() {
            let i = 2 * i as u16;
            if cell == self.table(Asset::LineEnds, i) {
                count += 1;
                let x = x.wrapping_add(self.table(Asset::NeighborX, i));
                let y = y.wrapping_add(self.table(Asset::NeighborY, i));
                self.add_object(x, y, self.table(Asset::LineObjects, i))?
            }
        }
        Ok(count)
    }
    fn open_lines(&mut self) -> Result<u16> {
        let cells = [0, 2, 4, 6].map(|i| self.look(self.table(Asset::NeighborCells, i)));
        let [x, y] = PLACE.map(|p| self.get(p(0)));
        self.open_around(x, y, cells)
    }
    /// Open the data nodes in a set of bits.
    fn open_nodes(&mut self, nodes: u16) -> Result<u16> {
        let mut count = 0;
        for i in (0..14).step_by(2) {
            if self.get(NODE[0](i)) >= 0x8000 {
                break;
            }
            let bit = self.table(Asset::NodeBitsAhead, i as u16);
            if nodes & bit == 0 {
                continue;
            }
            let open = self.get(Maze::NodesOpen(0));
            self.set(Maze::NodesOpen(0), open | bit);
            // Go to the cell between the node and its lines.
            let way = (0..8)
                .step_by(2)
                .find(|&k| self.look_from_node(i, self.table(Asset::NeighborCells, k)) == 7)
                .unwrap_or(8);
            let [x, y] = [0, 1].map(|k| {
                let step = self.table([Asset::LineStepsX, Asset::LineStepsY][k], way);
                self.add(NODE[k](i), step) << 4
            });
            let cells =
                [0, 2, 4, 6].map(|k| self.look_from_node(i, self.table(Asset::NeighborCells, k)));
            count += self.open_around(x, y, cells)?;
            self.drawing_time(2500)?
        }
        Ok(count)
    }
    fn look_from_node(&mut self, node: u32, offset: u16) -> u16 {
        let [x, y] = NODE.map(|p| self.get(p(node)));
        let cell = ((y << 5).wrapping_add(x) << 1).wrapping_add(self.get(Maze::Map(0)));
        MAZE.word(self, cell.wrapping_add(offset) as u32) & 0x3ff
    }
    /// Destroy all IC in the player's room. Returns how much.
    fn clear_room(&mut self) -> Result<u16> {
        let mut corner = self.cell(0, 0);
        let [mut x, mut y] = PLACE.map(|p| self.get(p(0)));
        let step = |v: u16| v.wrapping_sub(16);
        while MAZE.word(self, corner) & 0x3ff > 2 {
            corner -= 2;
            x = step(x)
        }
        (corner, x) = (corner + 2, x.wrapping_add(16));
        while MAZE.word(self, corner) & 0x3ff > 2 {
            corner -= 64;
            y = step(y)
        }
        (corner, y) = (corner + 64, y.wrapping_add(16));
        let mut size = [0u32; 2];
        for (n, stride) in size.iter_mut().zip([2, 64]) {
            while *n < 32 && MAZE.word(self, corner + stride * *n) & 0x3ff != 0 {
                *n += 1
            }
        }
        let mut count = 0;
        for row in 0..size[1] {
            for col in 0..size[0] {
                let cell = MAZE.word(self, corner + 64 * row + 2 * col) & 0x3ff;
                if (8..16).contains(&cell) {
                    let x = x.wrapping_add(16 * col as u16);
                    let y = y.wrapping_add(16 * row as u16);
                    self.add_object(x, y, 2)?;
                    count += 1
                }
            }
            self.drawing_time(250 * size[0] as u64)?
        }
        Ok(count)
    }

    /// The picture's part of the interrupt.
    pub(crate) fn matrix_vblank(&mut self) {
        self.send_sprites();
        for (camera, back) in CAMERA.into_iter().zip([Maze::BackX(0), Maze::BackY(0)]) {
            let v = self.get(camera);
            self.set(back, v / 2)
        }
        self.devices.graphics_cost(8);
        crate::devices::video::colors(&mut self.devices, 0, &[0, 0, 0xe0, 1]);
        crate::devices::video::colors(&mut self.devices, 5, &[0xe0, 3]);
        let v = self.get(Maze::TextScroll(0));
        self.devices.set(Scroll(2, Axis::Y), v);
        MAZE_LINES.set_word(self, 4, v);
        for (layer, axis, p) in [
            (0, Axis::X, CAMERA[0]),
            (0, Axis::Y, CAMERA[1]),
            (1, Axis::X, Maze::BackX(0)),
            (1, Axis::Y, Maze::BackY(0)),
        ] {
            let v = self.get(p);
            self.devices.set(Scroll(layer, axis), v)
        }
        self.stage_time(500);
        // Two colors glow at different speeds.
        let frame = self.get(Field::FrameNumber(0));
        for (mask, phase, color) in [(15, Maze::SlowGlow(0), 9), (7, Maze::FastGlow(0), 13)] {
            if frame & mask == 0 {
                let i = self.get(phase);
                let color_word = self.data16(Asset::FlashColors + i as u32);
                self.devices.graphics_cost(3);
                crate::devices::video::colors(&mut self.devices, color, &color_word.to_le_bytes());
                self.set(phase, (i + 2) & 3)
            }
        }
        // Clear the line below the messages.
        let line = self.get(Maze::TextScroll(0)).wrapping_add(0xe8) & 0xf8;
        self.devices.graphics_cost(66);
        crate::devices::video::tiles(&mut self.devices, line << 2 | 0x800, &[0; 64]);
        self.stage_time(900);
        let at = self.get(Maze::TextWasAt(0));
        self.devices.graphics_cost(4);
        crate::devices::video::tiles(&mut self.devices, at, &0u16.to_le_bytes());
        self.send_queue();
        let at = self.get(Maze::TextAt(0));
        self.set(Maze::TextWasAt(0), at);
        self.devices.graphics_cost(4);
        crate::devices::video::tiles(&mut self.devices, at, &0x2c02u16.to_le_bytes());
        self.stage_buttons()
    }
    fn send_queue(&mut self) {
        if self.get(Maze::Queued(0)) == 0 {
            return;
        }
        self.devices.graphics_cost(2);
        for t in std::mem::take(&mut self.devices.state().queue) {
            self.devices.elapse(64);
            let target = crate::devices::picture::Target::Tiles(t.dest, 1);
            let source = Source::Table(t.source);
            self.devices.blit(target, source, t.size, false, 9);
            self.stage_time(100)
        }
        // The end of the queue, and emptying it.
        self.devices.elapse(32);
        self.set(Maze::Queued(0), 0)
    }
}
/// Tiles of 16 pixels take two columns and rows of the tile sheet.
fn screen_tile(tile: u16) -> u16 {
    ((tile & 0x3f8) << 1 | tile & 7) << 1 | tile & 0xfc00
}
