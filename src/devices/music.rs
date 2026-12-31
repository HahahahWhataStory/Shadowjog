//! Lua music shares the game's 32 kHz output clock. Keep the original SPC
//! running for effects and port handshakes, even while a second SPC plays.
use super::Clock;
use crate::Result;
use meru_interface::AudioSample;
use std::{
    collections::VecDeque,
    fs::File,
    io::{ErrorKind, Read},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};
use super_sabicom::spc::{Spc, SpcFile};
use symphonia::core::{
    audio::SampleBuffer, codecs::Decoder, errors::Error, formats::FormatReader,
    io::MediaSourceStream, probe::Hint,
};

const RATE: u32 = 32000;

#[derive(Default)]
pub(crate) struct Music {
    pub player: Option<Player>,
    pub playing: bool,
    mono: bool,
    volume: [u8; 2],
    level: [u8; 2],
}

impl Music {
    // Follow the same changes as the sound driver, including the quieter
    // character menu and positional levels set by Lua's set_sound_level.
    pub fn command(&mut self, id: u8, value: u16) {
        match id {
            2 => self.volume = value.to_le_bytes(),
            4 => self.playing = false,
            13 => self.level = value.to_le_bytes(),
            20 => self.mono = value & 128 == 0,
            _ => {}
        }
    }

    pub fn mix(&mut self, samples: &mut [AudioSample]) {
        let Some(player) = &mut self.player else {
            return;
        };
        if !self.playing {
            return;
        }
        let gain: [f32; 2] =
            std::array::from_fn(|i| self.volume[i] as f32 * self.level[i] as f32 / (127. * 64.));
        let add = |dest: &mut AudioSample, [mut l, mut r]: [f32; 2]| {
            l *= gain[0];
            r *= gain[1];
            if self.mono {
                l = (l + r) * 0.5;
                r = l;
            }
            dest.left = dest.left.saturating_add(l as i16);
            dest.right = dest.right.saturating_add(r as i16);
        };
        if let Err(e) = player.render(samples, add) {
            eprintln!("Music stopped: {e}");
            self.player = None;
            self.playing = false;
        }
    }
}

pub(crate) enum Player {
    Chip(Box<Chip>),
    Recording(Box<Recording>),
}

impl Player {
    pub fn open(path: &Path) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let result = match ext.as_str() {
            "spc" => Chip::open(path).map(|chip| Self::Chip(Box::new(chip))),
            "wav" | "flac" | "ogg" | "mp3" => {
                Recording::open(path).map(|r| Self::Recording(Box::new(r)))
            }
            _ => Err("expected .spc, .wav, .flac, .ogg or .mp3".into()),
        };
        result.map_err(|e| format!("{}: {e}", path.display()))
    }

    fn render(
        &mut self,
        samples: &mut [AudioSample],
        add: impl Fn(&mut AudioSample, [f32; 2]),
    ) -> Result {
        match self {
            Self::Chip(chip) => {
                let audio = chip.render(samples.len())?;
                for (dest, s) in samples.iter_mut().zip(audio) {
                    add(dest, [s.left as f32, s.right as f32]);
                }
            }
            Self::Recording(r) => {
                for dest in samples {
                    add(dest, r.next()?);
                }
            }
        }
        Ok(())
    }
}

pub(crate) struct Chip {
    spc: Spc,
    clock: Clock,
    frames: u64,
}

impl Chip {
    fn open(path: &Path) -> Result<Self> {
        let mut bytes = vec![0; 0x10200];
        File::open(path)
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        if !bytes.starts_with(b"SNES-SPC700 Sound File Data v0.30\x1a\x1a")
            || !matches!(bytes[0x23], 0x1a | 0x1b)
        {
            return Err("invalid SPC header".into());
        }
        // Only the machine state is needed. Skip optional text/binary ID666 tags.
        let image = SpcFile {
            pc: u16::from_le_bytes([bytes[0x25], bytes[0x26]]),
            a: bytes[0x27],
            x: bytes[0x28],
            y: bytes[0x29],
            psw: bytes[0x2a],
            sp: bytes[0x2b],
            ram: bytes[0x100..0x10100].to_vec(),
            ..Default::default()
        };
        // make_spc restores CPU and I/O registers only in super-sabicom 0.2.
        let mut spc = image.make_spc();
        spc.dsp.ram = image.ram;
        if spc.ioregs.rom_enable {
            spc.dsp.ram[0xffc0..].copy_from_slice(&bytes[0x101c0..]);
        }
        for (reg, &value) in bytes[0x10100..0x10180].iter().enumerate() {
            spc.dsp.write(reg as u8, value);
        }
        Ok(Self {
            spc,
            clock: Clock::default(),
            frames: 0,
        })
    }

    fn render(&mut self, frames: usize) -> Result<&[AudioSample]> {
        self.spc.clear_audio_buffer();
        self.frames += frames as u64;
        // Invert the emulator's master-to-SPC ratio, 32 cycles per sample.
        self.clock.ticks = (self.frames * 32 * 214772).div_ceil(10240);
        // Unsupported SPC instructions (including STOP) panic in the emulator.
        catch_unwind(AssertUnwindSafe(|| self.spc.tick(&mut self.clock)))
            .map_err(|_| "unsupported SPC program")?;
        Ok(&self.spc.audio_buffer().samples)
    }
}

// Decode a packet at a time so long tracks don't need to fit in memory.
pub(crate) struct Recording {
    path: PathBuf,
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    phase: u32,
    frames: VecDeque<[f32; 2]>,
}

impl Recording {
    fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let source = MediaSourceStream::new(Box::new(file), Default::default());
        let options = symphonia::core::formats::FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let reader = symphonia::default::get_probe()
            .format(&Hint::new(), source, &options, &Default::default())
            .map_err(|e| e.to_string())?
            .format;
        let track = reader.default_track().ok_or("no audio track")?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &Default::default())
            .map_err(|e| e.to_string())?;
        let mut audio = Self {
            path: path.into(),
            track: track.id,
            reader,
            decoder,
            rate: 0,
            phase: 0,
            frames: VecDeque::new(),
        };
        if !audio.packet()? {
            return Err("empty audio track".into());
        }
        Ok(audio)
    }

    fn packet(&mut self) -> Result<bool> {
        loop {
            let packet = match self.reader.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(false),
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let audio = self.decoder.decode(&packet).map_err(|e| e.to_string())?;
            if audio.frames() == 0 {
                continue;
            }
            let spec = *audio.spec();
            let channels = spec.channels.count();
            if !(1..=2).contains(&channels) || !(1..=384000).contains(&spec.rate) {
                return Err("expected mono or stereo audio up to 384 kHz".into());
            }
            self.rate = spec.rate;
            let mut buffer = SampleBuffer::<i16>::new(audio.frames() as u64, spec);
            buffer.copy_interleaved_ref(audio);
            self.frames.extend(
                buffer
                    .samples()
                    .chunks_exact(channels)
                    .map(|pair| [pair[0] as f32, pair[channels - 1] as f32]),
            );
            return Ok(true);
        }
    }

    fn next(&mut self) -> Result<[f32; 2]> {
        while self.frames.len() < 2 + (self.phase / RATE) as usize {
            if !self.packet()? {
                // Restart the codec with fresh state, retaining fractional time.
                let mut next = Self::open(&self.path)?;
                next.phase = self.phase;
                self.frames.append(&mut next.frames);
                next.frames = std::mem::take(&mut self.frames);
                *self = next;
            }
        }
        while self.phase >= RATE {
            self.frames.pop_front();
            self.phase -= RATE;
        }
        let t = self.phase as f32 / RATE as f32;
        self.phase += self.rate;
        Ok(std::array::from_fn(|i| {
            self.frames[0][i] * (1. - t) + self.frames[1][i] * t
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morgue_spc_plays_over_effects() {
        let path = Path::new("mods/morgue/cold_storage.spc");
        let mut music = Music {
            player: Some(Player::open(path).unwrap()),
            playing: true,
            ..Default::default()
        };
        music.command(2, 0x7f7f);
        music.command(13, 0x2020);
        let mut output = vec![AudioSample::new(100, -100); 32000];
        music.mix(&mut output);
        assert!(output.iter().any(|s| s.left.abs_diff(100) > 1000));
        assert!(output.iter().any(|s| s.right.abs_diff(-100) > 1000));
        assert!(output.iter().any(|s| s.left - s.right != 200));
        music.command(20, 0);
        output.fill(AudioSample::new(100, -100));
        music.mix(&mut output);
        assert!(output.iter().all(|s| s.left - s.right == 200));
        music.command(4, 6);
        let before = output.clone();
        music.mix(&mut output);
        assert!(output == before);
    }

    #[test]
    fn recording_resamples_and_loops() {
        // Four mono 16 kHz samples. The last interpolation spans the loop.
        let path = std::env::temp_dir().join(format!("shadowjog-{}-loop.wav", std::process::id()));
        let mut wav = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\x08\0\0\0".to_vec();
        for v in [0i16, 200, 400, 200] {
            wav.extend(v.to_le_bytes());
        }
        std::fs::write(&path, wav).unwrap();
        let mut recording = Recording::open(&path).unwrap();
        for _ in 0..3 {
            for n in [0., 100., 200., 300., 400., 300., 200., 100.] {
                assert_eq!(recording.next().unwrap(), [n; 2]);
            }
        }
        drop(recording);
        std::fs::remove_file(path).unwrap();
    }
}
