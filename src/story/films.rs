//! The travel films between two scenes, and the ending with its flight over
//! the city and the credits. Each film draws a landscape that scrolls at three
//! speeds behind a vehicle.
use crate::Game;
use crate::Result;
use crate::assets::{Asset, Place};
use crate::devices::settings::{Axis, DARK, Setting::*};
use crate::state::tables::*;
use crate::state::{Field, Film};

const ENDING: u16 = 0x14;
const NONE: u16 = 0xffff;

impl Game<'_> {
    fn film_table(&mut self, table: Asset) -> u16 {
        let film = self.get(Film::Number(0)) << 1;
        self.data16(table + film as u32)
    }
    fn film_mirrored(&mut self) -> bool {
        self.get(Film::Number(0)) >= 0x8000
    }

    /// Bit 15 mirrors a film. The stop is where the ferry begins.
    pub(crate) fn film(&mut self, film: u16, stop: u16) -> Result {
        if film == ENDING {
            return self.ending();
        }
        self.mark("travel film");
        self.reset_film();
        self.set(Film::Number(0), film);
        self.set(Film::Column(0), stop);
        self.set(Field::FreeSprites(0), 0);
        self.clear_stage()?;
        self.film_layers();
        for (p, table) in [
            (Film::SpeedGoal(0), Asset::FilmSpeeds),
            (Film::SpeedStep(0), Asset::FilmSpeedUps),
        ] {
            let v = self.film_table(table);
            self.set(p, v)
        }
        let list = self.film_table(Asset::FilmStages) as u32;
        self.set_stage(Asset::StageData + list)?;
        self.drawing_time(150_000)?;
        if self.film_mirrored() {
            self.mirror_landscape()?
        }
        // The lines of the train's landscape end three bytes late. What the
        // original finds there are the tiles.
        for i in 183..186 {
            let tables = &mut self.devices.state().tables;
            tables.film_lines[i] = tables.stage_tiles[i]
        }
        let height = self.film_table(Asset::FilmHeights);
        self.place_vehicle(height);
        for p in [
            Film::HeightChange(0),
            Film::Time(0),
            Film::Count(0),
            Film::Speed(0),
            Film::Distance(0),
        ] {
            self.set(p, 0)
        }
        self.unpack(Asset::Font, CREDITS_FONT, None)?;
        self.unpack(Asset::CreditsText, CREDITS, None)?;
        self.clear_page();
        let window = self.film_table(Asset::FilmWindows);
        self.film_window(Source::Asset(Asset::StageData + window as u32), 0x13);
        self.set(Film::Light(0), 15);
        let music = self.film_table(Asset::FilmMusic);
        if music < 0x8000 {
            self.play_music(music)?
        }
        let sound = self.film_table(Asset::FilmSounds);
        if sound != 0 {
            self.sound_command(15, 1)?;
            self.sound_sample(sound as u8)?;
            self.sound_command(7, sound)?
        }
        self.move_film()?;
        self.start_interrupts();
        // The trip, then slowing down before the end.
        'film: for part in 0..2 {
            if part == 1 {
                let step = self.film_table(Asset::FilmSlowDowns);
                self.set(Film::SpeedStep(0), step);
                self.set(Film::SpeedGoal(0), 0)
            }
            for _ in 0..=self.film_table([Asset::FilmTimes, Asset::FilmStopTimes][part]) {
                self.stage_frame()?;
                self.controller_edges()?;
                self.move_film()?;
                if self.get(Field::Held(0)) & 0x9000 != 0 {
                    break 'film;
                }
            }
        }
        self.sound_request(0)?;
        self.sound_command(7, 0x2e)?;
        self.set_low(Film::Light(0), 0);
        while self.high(Film::Light(0)) != 0 {
            self.drawing_time(20)?
        }
        self.stage_frame()?;
        self.stop_interrupts();
        self.devices.set_line_channels(0);
        self.set(Field::LoadedSample(0), 0);
        self.set(Field::EffectChannels(0), 0);
        self.set(Field::ActiveTrack(0), 0xffff);
        self.leave_stage();
        Ok(())
    }
    fn film_layers(&mut self) {
        self.settings(&crate::devices::video::STAGE_LAYERS)
    }
    /// Show the film between two curved edges, by a table of line widths.
    fn film_window(&mut self, table: Source, layers: u8) {
        self.devices
            .line_effect(7, crate::devices::line_effects::Effect::Edges, table);
        self.devices.set_line_channels(0x80);
        self.settings(&[
            (Windows(0), 0x33),
            (Windows(1), 3),
            (Windows(2), 3),
            (MaskedMain, layers.into()),
            (WindowLogic(0), 0),
            (WindowLogic(1), 0),
        ]);
    }
    /// Turn the landscape around, tile by tile.
    fn mirror_landscape(&mut self) -> Result {
        for row in (0..30).rev() {
            for i in 0..16 {
                let [a, b] = [i, 31 - i].map(|i| 64 * row + 2 * i);
                let [left, right] = [a, b].map(|p| STAGE_TILES.word(self, p) ^ 0x4000);
                STAGE_TILES.set_word(self, a, right);
                STAGE_TILES.set_word(self, b, left);
                self.drawing_time(400)?
            }
        }
        self.devices.graphics_cost(2);
        for i in 0..0x3c0 {
            let v = STAGE_TILES.word(self, 2 * i);
            self.devices.graphics_cost(2);
            crate::devices::video::tiles(&mut self.devices, i as u16, &v.to_le_bytes());
            self.drawing_time(60)?
        }
        Ok(())
    }
    /// The vehicle's sprites: column in the low byte, row in the high.
    fn place_vehicle(&mut self, at: u16) {
        let mirrored = self.film_mirrored();
        let at = if mirrored {
            at & 0xff00 | 0xc0u8.wrapping_sub(at as u8) as u16
        } else {
            at
        };
        for i in [4, 0] {
            let [step, tile] =
                [Asset::VehicleSteps, Asset::VehicleTiles].map(|p| self.data16(p + i));
            let (step, tile) = if mirrored {
                ((step ^ 0xff).wrapping_add(1), tile ^ 0x4000)
            } else {
                (step, tile)
            };
            STAGE_SPRITES.set_word(self, i, step.wrapping_add(at));
            STAGE_SPRITES.set_word(self, i + 2, tile)
        }
        STAGE_SPRITES_HIGH.set_word(self, 0, 10)
    }
    /// An empty page of credits, with a color for every line.
    fn clear_page(&mut self) {
        for i in (0..0x800).step_by(2) {
            CREDITS_PAGE.set_word(self, i, 0x2000);
            if i % 32 == 0 {
                self.devices.sync()
            }
        }
        CREDITS_COLORS.set_word(self, 0, 0x134c);
        CREDITS_COLORS.set_word(self, 0x82, 0);
        for i in (0..0x80).step_by(2) {
            CREDITS_COLORS.set_word(self, 2 + i, 0x1301)
        }
        self.devices.sync();
        self.devices.line_effect(
            5,
            crate::devices::line_effects::Effect::Layers,
            Source::Table(CREDITS_COLORS),
        );
    }

    /// What each film does in every frame.
    fn move_film(&mut self) -> Result {
        match self.get(Film::Number(0)) & 0x7fff {
            0 => self.drive(),
            1 => self.ride_train(),
            2 => {
                self.fly();
                Ok(())
            }
            3 => {
                self.sail(1);
                Ok(())
            }
            4 => {
                self.sail(0xffff);
                Ok(())
            }
            5 => self.roll_credits(),
            film => Err(format!("unknown travel film {film}")),
        }?;
        self.drawing_time(1500)
    }
    /// The far landscape's position, and a sixteenth of the distance.
    fn far(&mut self, ahead: u16) -> (u16, u16) {
        let distance = self.get(Film::Distance(0));
        let step = distance.wrapping_add(ahead) >> 4;
        if self.film_mirrored() {
            (distance >> 7 ^ 0x1ff, step.wrapping_neg())
        } else {
            (distance >> 7, step)
        }
    }
    /// Let the lines scroll by the table just written.
    fn scroll_lines(&mut self, channels: u8) {
        self.devices.line_effect(
            6,
            crate::devices::line_effects::Effect::Landscape,
            Source::Table(FILM_LINES),
        );
        self.devices.set_line_channels(channels);
    }
    fn bump(&mut self, bump: u8) {
        let height = self.film_table(Asset::FilmHeights);
        let up = (bump.wrapping_neg() as u16) << 8;
        self.place_vehicle(height.wrapping_add(up));
        self.set(Film::HeightChange(0), bump as u16)
    }
    /// The sound of the engine follows the speed.
    fn drive(&mut self) -> Result {
        if self.get(Field::FrameNumber(0)) & 7 == 0 {
            self.sound_command(15, 3)?;
            let speed = self.get(Film::Speed(0));
            let pitch = ((speed & 0x3c0) << 4 | speed) << 2 & 0xff00;
            self.sound_command(7, pitch + 14)?
        }
        let i = self.get(Film::Distance(0)) >> 11 & 7;
        let bump = self.data8(Asset::RoadBumps + i as u32) & 3;
        self.bump(bump);
        Ok(())
    }
    fn ride_train(&mut self) -> Result {
        self.sound_command(15, 1)?;
        self.sound_command(7, 0x4427)?;
        let far = self.far(0).0;
        let step = self.far(0x3f00).1;
        self.settings(&[(Scroll(1, Axis::Y), 0x50)]);
        for (i, v) in [0x67, far as u8, 0].into_iter().enumerate() {
            FILM_LINES.set(self, i as u32, v)
        }
        let mut at = far << 8;
        for i in 1..=60 {
            FILM_LINES.set_word(self, 3 * i, 1);
            at = at.wrapping_add(step);
            FILM_LINES.set_word(self, 1 + 3 * i, at.swap_bytes());
            self.drawing_time(200)?
        }
        FILM_LINES.set(self, 186, 0);
        self.scroll_lines(0xc0);
        let i = self.get(Film::Distance(0)) >> 8 & 15;
        let bump = self.data8(Asset::RailBumps + i as u32) & 7;
        self.bump(bump);
        self.sound_command(24, ((bump as u16) << 4) + 0x264)
    }
    /// The horizon sinks with the speed. Returns the number of lines above it.
    fn horizon(&mut self) -> u8 {
        let speed = self.get(Film::Speed(0)) as u8;
        self.devices
            .set(Scroll(1, Axis::Y), 8u8.wrapping_sub(speed).into());
        let lines = speed.wrapping_sub(6);
        if lines == 0 || lines >= 128 { 1 } else { lines }
    }
    fn fly(&mut self) {
        let (far, step) = self.far(0);
        let lines = self.horizon();
        for (i, v) in [lines, 0, 0].into_iter().enumerate() {
            FILM_LINES.set(self, i as u32, v)
        }
        FILM_LINES.set(self, 0x8a, 0);
        let mut at = far << 8;
        for i in (3..=0x87).rev().step_by(3) {
            FILM_LINES.set_word(self, i, 1);
            FILM_LINES.set_word(self, 1 + i, at.swap_bytes());
            at = at.wrapping_add(step);
            self.stage_time(200)
        }
        self.scroll_lines(0xc0);
        self.set(Film::HeightChange(0), 0)
    }
    /// The ferry waits between its steps.
    fn sail(&mut self, step: u16) {
        let from = self.get(Film::Column(0));
        let to = from.wrapping_add(step);
        self.set(Film::Column(2), to);
        let rise = self.get(Film::Time(0)).wrapping_sub(step);
        self.set(Film::Time(0), rise);
        let count = self.low(Film::Count(0));
        let at = if count == 0x80 {
            to
        } else {
            self.set_low(Film::Count(0), count + 1);
            self.devices.set(Scroll(1, Axis::Y), rise & 255);
            from
        };
        let at = at.wrapping_mul(3).swap_bytes();
        STAGE_SPRITES.set_word(self, 0x1c, 0x8aafu16.wrapping_sub(at));
        STAGE_SPRITES.set_word(self, 0x1e, 0x3008)
    }

    /// The credits, over the landscape of the flight.
    fn roll_credits(&mut self) -> Result {
        self.set(Field::Held(0), 0);
        self.devices
            .queue_tiles(0x800, Source::Table(CREDITS_PAGE), 0x800);
        self.devices.sync();
        let far = self.get(Film::Distance(0)) >> 7 ^ 0x1ff;
        let lines = self.horizon();
        let [low, high] = far.to_le_bytes();
        let [near_low, near_high] = (far << 1).to_le_bytes();
        let table = [lines, 0, 0, 0x28, near_low, near_high, 1, low, high, 0];
        for (i, v) in table.into_iter().enumerate() {
            FILM_LINES.set(self, i as u32, v)
        }
        self.scroll_lines(0xe0);
        self.set(Film::HeightChange(0), 0);
        let time = self.get(Film::Time(0));
        if time == 0 {
            self.set(Film::Time(0), 500);
            return self.write_page();
        }
        let time = time - 1;
        self.set(Film::Time(0), time);
        // Light the lines from the middle outwards, and darken them again.
        let (time, color) = if time >= 0x1b4 {
            (time - 0x1b4, 0x1701)
        } else if time < 0x40 {
            (time, 0x1301)
        } else {
            return Ok(());
        };
        for line in [time, time + 0x23] {
            if line == time || line >= 0x40 {
                // Every other line, from below.
                let line = line ^ 0x3f;
                let line = (line << 1 | (line >= 0x20) as u16) & 0x3f;
                CREDITS_COLORS.set_word(self, 2 + 2 * line as u32, color)
            }
        }
        Ok(())
    }
    /// The next page, its lines centered.
    fn write_page(&mut self) -> Result {
        self.clear_page();
        let mut p = self.get(Film::Count(0));
        let byte = |g: &mut Self, p: u16| CREDITS.get(g, p as u32);
        let lines = byte(self, p);
        if lines == 0 {
            return Ok(());
        }
        p += 1;
        let mut at = 0x380 - 64 * lines as u16;
        for _ in 0..lines {
            let mut length = 0;
            while byte(self, p + length) != 0 {
                length += 1
            }
            at += 32u16.wrapping_sub(length) & 0xfe;
            loop {
                let c = byte(self, p);
                p += 1;
                if c == 0 {
                    break;
                }
                let glyph = c.wrapping_sub(0x20) << 1;
                let glyph = CREDITS_FONT.get(self, glyph as u32);
                CREDITS_PAGE.set(self, at as u32, glyph);
                at += 2;
                self.drawing_time(300)?
            }
            at = (at + 128) & 0xffc0
        }
        self.set(Film::Count(0), p);
        Ok(())
    }

    /// The interrupt of the films.
    pub(crate) fn film_vblank(&mut self) {
        self.send_sprites();
        let far = self.far(0).0;
        let height = self.get(Film::HeightChange(0));
        self.settings(&[(Scroll(1, Axis::X), far), (Scroll(0, Axis::Y), height)]);
        let goal = self.get(Film::SpeedGoal(0));
        let step = self.get(Film::SpeedStep(0));
        let speed = self.get(Film::Speed(0));
        let speed = if speed > goal {
            speed.saturating_sub(step).max(goal)
        } else {
            speed.wrapping_add(step).min(goal)
        };
        self.set(Film::Speed(0), speed);
        let distance = self.get(Film::Distance(0));
        self.set(Film::Distance(0), distance.wrapping_add(speed));
        let light = self.high(Film::Light(0));
        self.devices
            .set(Brightness, if light == 0 { DARK } else { light.into() });
        let goal = self.low(Film::Light(0));
        let light = match light.cmp(&goal) {
            std::cmp::Ordering::Less => light + 1,
            std::cmp::Ordering::Equal => light,
            std::cmp::Ordering::Greater => light - 1,
        };
        self.set_high(Film::Light(0), light);
        self.stage_buttons()
    }

    /// Fly away over the city.
    fn ending(&mut self) -> Result {
        self.mark("ending");
        self.reset_film();
        self.sound_request(0)?;
        self.sound_programs(3)?;
        for i in (0..32).step_by(2) {
            self.set(Film::Pose(i), NONE)
        }
        for p in [Film::Count(0), Film::Time(0), Film::Light(0)] {
            self.set(p, 0)
        }
        self.set(Field::FreeSprites(0), 0);
        self.clear_stage()?;
        self.film_layers();
        self.set_stage(Asset::CityStage)?;
        for i in 0.. {
            let entry = Asset::CityMaps + 6 * i;
            let [low, bank, dest] = [0, 2, 4].map(|k| self.data16(entry + k));
            if low == 0 {
                break;
            }
            self.unpack(
                Place::linked(bank as u8, low),
                CITY_PAGES.at(dest as u32 - 0x4e84),
                None,
            )?
        }
        for i in (0..0x800).step_by(2) {
            let v = CITY.word(self, i);
            CITY.set_word(self, i, v | 0x2000);
            self.drawing_time(40)?
        }
        self.set(Film::Number(0), 0);
        for i in 0..4 {
            let entry = Asset::Flyers + 6 * i;
            let [pose, x, y] = [0, 2, 4].map(|k| self.data16(entry + k));
            let i = 2 * i;
            self.set(Film::Pose(i), pose + 0x3c);
            self.set(Film::Column(i), x / 2);
            self.set(Film::Row(i), y / 2 + 0x38)
        }
        self.drawing_time(300_000)?;
        self.set_stage(Asset::EndingStage)?;
        for (p, v) in [
            (Film::Pose(0), 0x36),
            (Film::Pose(2), 0x36),
            (Film::Pose(4), NONE),
            (Film::Pose(6), NONE),
            (Film::Pose(16), 0x28),
            (Film::Column(16), 0x6c),
            (Film::Row(16), 0x4c),
            (Film::Column(18), 0xffff),
            (Film::Row(18), 0xffff),
        ] {
            self.set(p, v)
        }
        for (id, arg) in [(3, 0xa0a), (15, 3), (8, 0x7f7f), (2, 0x7f7f)] {
            self.sound_command(id, arg)?
        }
        self.devices.reset_seed_sample();
        for i in 0..14 {
            let v = self.data8(Asset::CityWindow + i);
            CITY_WINDOW.set(self, i, v)
        }
        self.film_window(Source::Table(CITY_WINDOW), 0x17);
        self.sound_command(15, 1)?;
        self.sound_sample(10)?;
        self.sound_request(3)?;
        self.sound_command(7, 0x440a)?;
        self.sound_command(15, 0xc0)?;
        self.start_interrupts();
        self.fade_stage(true)?;
        self.set(Film::Light(0), 0);
        self.set(Film::SpeedGoal(0), 0);
        self.set(Film::Distance(0), 0);
        for _ in 0..300 {
            self.stage_frame()?;
            self.controller_edges()?;
            self.move_ending()?;
            if self.get(Field::Held(0)) != 0 {
                break;
            }
        }
        self.fade_stage(false)?;
        self.stop_interrupts();
        // The stop is left over from the fade and means nothing here.
        self.film(0x8005, 0xff)?;
        self.set(Field::LoadedSample(0), 0);
        self.set(Field::ActiveTrack(0), 0);
        self.sound_request(0)?;
        self.sound_programs(0)?;
        self.set(Field::EffectChannels(0), 3);
        self.sound_command(15, 3)?;
        self.sound_command(3, 0x808)
    }
    fn move_ending(&mut self) -> Result {
        if self.get(Film::Pose(16)) >= 0x8000 {
            self.set(Film::Pose(16), 0x28)
        }
        if self.get(Film::Pose(4)) >= 0x8000 {
            for (p, v) in [
                (Film::Pose(4), 0x1a),
                (Film::Column(4), 0x64),
                (Film::Row(4), 0x63),
            ] {
                self.set(p, v)
            }
        }
        // Here it counts frames, for 100 of which there are explosions.
        let frame = self.get(Film::Light(0));
        if frame < 100 {
            if frame & 7 == 0 {
                let i = (frame >> 2 & 14) as u32;
                let [x, y] = [Asset::BlastX, Asset::BlastY].map(|p| self.data16(p + i) / 2);
                self.explode_ending(x, y + 0x38)?
            }
            self.set(Film::Pose(4), NONE)
        } else {
            // Faster and faster, to the left and half as fast upwards.
            let speed = (frame.wrapping_sub(70)).swap_bytes();
            for (p, speed) in [
                (Film::Column as fn(u32) -> Film, speed),
                (Film::Row, speed / 2),
            ] {
                let [high, low] = [p(16), p(18)].map(|p| self.get(p) as u32);
                let at = (high << 16 | low).wrapping_sub(speed as u32);
                self.set(p(16), (at >> 16) as u16);
                self.set(p(18), at as u16)
            }
        }
        self.drawing_time(1000)
    }
    /// In the last free place, with a sound from that side.
    fn explode_ending(&mut self, x: u16, y: u16) -> Result {
        let free = (0..16)
            .step_by(2)
            .rev()
            .find(|&i| self.get(Film::Pose(i)) >= 0x8000);
        let Some(i) = free else { return Ok(()) };
        self.set(Film::Pose(i), 0);
        self.set(Film::Row(i), y);
        self.set(Film::Column(i), x);
        let side = (x + 0x40) >> 5 & 15;
        let side = self.data16(Asset::BlastSides + 2 * side as u32);
        let sound = self.data16(Asset::BlastSounds + (i & 6));
        self.sound_command(7, side | sound)
    }
    /// The interrupt of the ending.
    pub(crate) fn ending_vblank(&mut self) {
        self.send_sprites();
        for i in (0..32).step_by(2) {
            STAGE_SPRITES_HIGH.set_word(self, i, 0)
        }
        self.set(Field::Local9(0), 0);
        self.stage_time(12000);
        let frame = self.get(Film::Light(0));
        for i in (0..18).step_by(2).rev() {
            let pose = self.get(Film::Pose(i));
            if pose >= 0x8000 {
                continue;
            }
            let poses = Asset::EndingPoses;
            let picture = self.data16(poses + pose as u32);
            let [x, y] = [Film::Column(i), Film::Row(i)].map(|p| self.get(p));
            self.draw_flyer(picture, x, y, if i == 4 { 0x2200 } else { 0x2000 });
            if frame & 3 == 0 {
                let next = match self.data16(poses + pose as u32 + 2) {
                    0xfffe => 0x36,
                    end @ 0x8000.. => end,
                    _ => pose + 2,
                };
                self.set(Film::Pose(i), next)
            }
        }
        self.set(Film::Light(0), frame.wrapping_add(1));
        let sprites = self.get(Field::Local9(0));
        self.hide_sprites(sprites as u32);
        self.stage_buttons()
    }
    /// A picture of several sprites, by columns and rows.
    fn draw_flyer(&mut self, picture: u16, x: u16, y: u16, style: u16) {
        let picture = 2 * picture as u32;
        let [width, height, tile, left, top] = [
            Asset::PictureWidths,
            Asset::PictureHeights,
            Asset::PictureTiles,
            Asset::PictureLeft,
            Asset::PictureTop,
        ]
        .map(|p| self.data16(p + picture));
        let left = x.wrapping_sub(left);
        if left.wrapping_add(8 * width) >= 0x100 + 8 * width {
            return;
        }
        let mut y = y.wrapping_sub(top);
        let mut first = style & 0xfe00 | tile;
        let mut sprite = self.get(Field::Local9(0)) as u32;
        for _ in 0..height {
            for column in 0..width {
                let x = left.wrapping_add(8 * column);
                STAGE_SPRITES.set_word(self, sprite + 2, first + column);
                if x >= 0x100 {
                    // The original drops the ninth bit of the index.
                    let i = sprite & 0xff;
                    let bit = self.data8(Asset::FlyerBits + (i >> 2 & 3));
                    let high = STAGE_SPRITES_HIGH.get(self, i >> 4);
                    STAGE_SPRITES_HIGH.set(self, i >> 4, high | bit)
                }
                STAGE_SPRITES.set_word(self, sprite, y << 8 | x & 0xff);
                sprite += 4;
                self.stage_time(1000)
            }
            y = y.wrapping_add(8);
            first += 16
        }
        self.set(Field::Local9(0), sprite as u16)
    }
}
