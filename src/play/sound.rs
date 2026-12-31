//! Talking to the sound chip: music, samples and commands. The chip is emulated
//! and runs the original's driver, which comes with the assets.
use crate::Game;
use crate::Result;
use crate::assets::Asset;
use crate::state::{Byte, Field, Ref};

// Original track IDs are bytes. Keep the underlying ID for scenes that
// inherit the previous music. Combat and conversations save the whole word.
const FILE_TRACK: u16 = 0x100;

impl Game<'_> {
    pub fn wait_port(&mut self, port: u8, expected: u8) -> Result {
        let start = self.devices.now();
        loop {
            if self.devices.receive_port(port) == expected {
                return Ok(());
            }
            if self.devices.now() - start > 21_477_272 * 6 {
                return Err(format!(
                    "SPC timeout waiting for port {port} = {expected:02X} at frame {}",
                    self.host.time()
                ));
            }
            // The original polls about every 42 clocks.
            if self.in_engine {
                self.drawing_time(36)?
            } else {
                self.clock(96)?
            }
        }
    }
    // The chip's start-up handshake. The final counter deliberately skips a value.
    pub fn boot_spc(&mut self) -> Result {
        self.wait_port(0, 0xaa)?;
        self.wait_port(1, 0xbb)?;
        let hw = &mut self.devices;
        for (p, value) in [(1, 0xbc), (2, 0), (3, 2), (0, 0xcc)] {
            hw.send_port(p, value)
        }
        self.wait_port(0, 0xcc)?;
        for (i, &byte) in self.rom.at(Asset::SoundDriver)[..0xb48].iter().enumerate() {
            self.devices.send_port(1, byte);
            self.devices.send_port(0, i as u8);
            self.wait_port(0, i as u8)?;
        }
        for (p, value) in [(1, 0), (2, 0), (3, 2), (0, 0x49)] {
            self.devices.send_port(p, value)
        }
        self.wait_port(1, 0xca)?;
        self.devices.send_port(0, 0);
        self.token = 0;
        self.command(8, 0)?;
        self.command(13, 0x2020)
    }
    pub fn command(&mut self, id: u8, arg: u16) -> Result {
        self.devices.music.command(id, arg);
        self.busy(130)?;
        self.wait_port(0, self.token)?;
        self.devices.send_port(2, arg as u8);
        self.devices.send_port(3, (arg >> 8) as u8);
        self.send(id)
    }
    fn send(&mut self, first: u8) -> Result {
        self.token = self.token.wrapping_add(1);
        self.devices.send_port(1, first);
        self.devices.send_port(0, self.token);
        if self.in_engine {
            self.busy(150)
        } else {
            self.clock(72)
        }
    }
    /// Time the original spends around each transfer while a game runs.
    fn busy(&mut self, clocks: u64) -> Result {
        if self.in_engine {
            self.drawing_time(clocks)?
        }
        Ok(())
    }
    fn transfer(&mut self, dest: u16, data: &[u8]) -> Result {
        self.wait_port(0, self.token)?;
        self.devices.send_port(2, (dest >> 8) as u8);
        self.send(dest as u8)?;
        for bytes in data.chunks(2) {
            self.busy(620)?;
            self.wait_port(0, self.token)?;
            self.devices.send_port(2, *bytes.get(1).unwrap_or(&0));
            self.send(bytes[0])?;
        }
        Ok(())
    }
    // Blocks combine repeated words and spans from different assets.
    pub fn sound_bank(&mut self, offset: usize) -> Result {
        self.command(4, 0)?;
        self.bank = self.rom.follow(Asset::SoundBanks + offset);
        self.set_place(Ref::Sound, self.bank);
        let src = self.rom.follow(self.bank + 2);
        let size = self.rom.u16(src) as usize - 2;
        let mut p = src + 4;
        let mut data = Vec::with_capacity(size);
        while data.len() < size {
            let count = self.rom.u16(p) as usize;
            p += 2;
            if count & 0x8000 != 0 {
                let pair = self.rom.u16(p).to_le_bytes();
                p += 2;
                for _ in 0..count & 32767 {
                    data.extend_from_slice(&pair)
                }
            } else {
                let a = self.rom.follow(p);
                p += 3;
                data.extend_from_slice(&self.rom.at(a)[..count]);
            }
        }
        assert_eq!(size, data.len());
        self.command(1, size as u16)?;
        self.transfer(self.rom.u16(src + 2), &data)
    }
    // Optional per-request blocks each have a separate destination.
    fn stream_record(&mut self, id: u8) -> Result {
        let mut entry = self.bank + 5;
        while self.rom.at(entry)[0] != 255 {
            if self.rom.at(entry)[0] != id {
                entry += 4;
                continue;
            }
            let src = self.rom.follow(entry + 1);
            let mut remaining = self.rom.u16(src) - 2;
            let mut dest = self.rom.u16(src + 2);
            let mut p = src + 4;
            while remaining > 0 {
                let count = self.rom.u16(p);
                assert!(count < 32768);
                let bytes = &self.rom.at(self.rom.follow(p + 2))[..count as usize];
                self.command(16, count)?;
                self.transfer(dest, bytes)?;
                dest = dest.wrapping_add(count);
                remaining -= count;
                p += 5;
            }
            break;
        }
        Ok(())
    }
    /// Play a track of the bank. A mode of 256 keeps the last one going.
    pub fn request(&mut self, id: u8, mode: u16) -> Result {
        self.command(4, 0)?;
        if id == 0 {
            return Ok(());
        }
        let mut p = self.bank + self.rom.u16(self.bank) as usize;
        while self.rom.at(p)[0] != 0 {
            if self.rom.at(p)[0] == id {
                self.stream_record(self.rom.at(p)[1])?
            }
            p += 2
        }
        self.stream_record(!id)?;
        self.command(4, id as u16 | mode)
    }
    /// Run a request from the engine. The state keeps the last token and
    /// the bank.
    fn driver(&mut self, run: impl FnOnce(&mut Self) -> Result) -> Result {
        self.token = self.byte(Byte::SoundToken);
        self.bank = self.place(Ref::Sound);
        self.in_engine = true;
        let result = run(self);
        self.in_engine = false;
        self.set_byte(Byte::SoundToken, self.token);
        result
    }
    pub(crate) fn sound_command(&mut self, id: u8, arg: u16) -> Result {
        self.driver(|g| g.command(id, arg))
    }
    pub(crate) fn sound_request(&mut self, id: u8) -> Result {
        self.driver(|g| g.request(id, 0))
    }
    pub(crate) fn sound_sample(&mut self, id: u8) -> Result {
        self.driver(|g| g.stream_record(id))
    }
    pub(crate) fn sound_programs(&mut self, set: usize) -> Result {
        self.driver(|g| g.sound_bank(set))
    }
    pub(crate) fn play_file(&mut self, path: &std::path::Path, base: u16) -> Result {
        let player = crate::devices::music::Player::open(path)?;
        self.devices.music.player = Some(player);
        self.mark(&format!("Music {}", path.display()));
        self.play_music(FILE_TRACK | (base & 0xff))
    }

    /// Load a track and start it. Zero only stops the old one.
    pub(crate) fn play_music(&mut self, track: u16) -> Result {
        let file = track & 0xff00 == FILE_TRACK;
        let external = file && self.devices.music.player.is_some();
        let track = if file && !external {
            track & 0xff
        } else {
            track
        };
        self.set(Field::ActiveTrack(0), track);
        self.driver(|g| {
            g.request(if external { 0 } else { track as u8 }, 0x100)?;
            g.command(13, 0x2020)?;
            g.command(2, 0x7f7f)
        })?;
        self.devices.music.playing = external;
        Ok(())
    }
    pub(crate) fn stop_music(&mut self) -> Result {
        self.set(Field::ActiveTrack(0), 0xffff);
        self.sound_command(2, 0)
    }
    /// Volume of the left and right speaker, for a sound at an
    /// actor or in the middle.
    fn pan(&mut self, volume: u8, actor: u16) -> u16 {
        let side = if actor >= 0x8000 {
            0x80
        } else {
            self.devices.elapse(220);
            let [x, y] = [Field::X(actor as u32), Field::Y(actor as u32)].map(|p| self.get(p));
            let v = y.wrapping_sub(x).wrapping_add(0x600);
            let v = if v < 0x8000 { v } else { 0 };
            (v.saturating_sub(self.get(Field::ScrollX(0))) >> 2).min(255)
        };
        let right = side >> 1;
        let part = |side: u16| (volume as u16 * side) >> 8;
        part(right) << 8 | part(right ^ 0x7f)
    }
    pub(crate) fn sound_effect(
        &mut self,
        sound: u16,
        volume: u16,
        actor: u16,
        channels: u16,
    ) -> Result {
        let sample = self.data16(Asset::SoundSamples + sound as u32);
        if sample >= 0x8000 && sample != self.get(Field::LoadedSample(0)) {
            self.set(Field::LoadedSample(0), sample);
            self.driver(|g| g.stream_record(sample as u8))?
        }
        let pan = self.pan(volume as u8, actor);
        self.drawing_time(500)?;
        self.sound_command(6, pan)?;
        if channels == 0 {
            return Err("sound effect without channels".into());
        }
        if channels != self.get(Field::EffectChannels(0)) {
            self.set(Field::EffectChannels(0), channels);
            self.sound_command(15, channels)?
        }
        self.sound_command(5, sample | 0xff00)
    }
    /// The same with the original's four arguments.
    pub(crate) fn sound_service(&mut self) -> Result {
        let [actor, sound, volume, channels] = [0, 2, 4, 6].map(|p| self.get(Field::Argument(p)));
        self.sound_effect(sound, volume, actor, channels)
    }
    pub(crate) fn music_volume(&mut self, volume: u16, actor: u16) -> Result {
        let pan = self.pan(volume as u8, actor);
        self.drawing_time(500)?;
        self.sound_command(13, pan)
    }
    pub fn movie_sound(&mut self) -> Result {
        for (id, value) in [(3, 0xa0a), (15, 3), (8, 0x7f7f), (2, 0x7f7f)] {
            self.command(id, value)?
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs ROM assets"]
    fn morgue_music_follows_scene_and_settings() {
        let mut g = crate::test_game(usize::MAX);
        let dir =
            std::env::temp_dir().join(format!("shadowjog-{}-scene-music", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy("tests/fixtures/jazz.spc", dir.join("jazz.spc")).unwrap();
        std::fs::write(
            dir.join("music.lua"),
            r#"
            register_scene_music(SCENE.morgue_003, "jazz.spc")
            register_scene_music(SCENE.morgue_012, "jazz.spc")
        "#,
        )
        .unwrap();
        g.mods = Some(dir.clone());
        g.scripts = Some(g.load_scripts().unwrap());
        g.devices.enable_fast_assets();
        g.devices.frame_events(false, true);
        g.boot_spc().unwrap();
        g.restore_settings().unwrap();
        g.begin(crate::story::title::Choice::New).unwrap();
        assert!(g.devices.music.playing);
        let old = g.get(Field::ActiveTrack(0));
        // Combat and conversations save and restore the active track.
        g.play_music(6).unwrap();
        assert!(!g.devices.music.playing);
        g.play_music(old).unwrap();
        assert!(g.devices.music.playing);
        g.load_scene(5).unwrap();
        assert!(g.devices.music.player.is_none());
        assert!(g.get(Field::ActiveTrack(0)) < FILE_TRACK);
        g.load_scene(0x12).unwrap();
        assert!(g.devices.music.playing);
        g.set(Field::MusicSetting(0), 1);
        g.load_scene(3).unwrap();
        assert!(g.devices.music.player.is_none());
        assert_eq!(g.get(Field::ActiveTrack(0)), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
