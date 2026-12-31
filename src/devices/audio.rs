//! Sends the output of the emulated sound chip to the speakers.
use cpal::{
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use meru_interface::AudioBuffer;
use rtrb::{Consumer, Producer, RingBuffer};

type Stereo = [f32; 2];

pub struct Output {
    _stream: Stream,
    feed: Feed,
}

struct Frame {
    samples: Stereo,
    transition: bool,
}

// The game produces a batch every video frame. Only the device callback
// consumes it, in blocks whose timing and size are independent of video.
struct Feed {
    tx: Producer<Frame>,
    rate: u32,
    phase: f64,
    correction: f64,
    previous: Stereo,
    silent: bool,
    transition: bool,
}

struct Playback {
    rx: Consumer<Frame>,
    prefill: usize,
    playing: bool,
    last: Stereo,
    from: Stereo,
    fade: usize,
    remaining: usize,
}

fn pipeline(rate: u32) -> (Feed, Playback) {
    // Scene loads can deliver several frames at once, followed by a pause.
    // Leave room for those bursts without increasing the startup delay.
    let (tx, rx) = RingBuffer::new((rate / 5) as usize);
    let feed = Feed {
        tx,
        rate,
        phase: 0.,
        correction: 0.,
        previous: [0.; 2],
        silent: false,
        transition: false,
    };
    let playback = Playback {
        rx,
        prefill: (rate / 20) as usize,
        playing: false,
        last: [0.; 2],
        from: [0.; 2],
        fade: (rate / 250).max(1) as usize,
        remaining: 0,
    };
    (feed, playback)
}

fn interpolate(a: Stereo, b: Stereo, t: f32) -> Stereo {
    std::array::from_fn(|i| a[i] + t * (b[i] - a[i]))
}

impl Playback {
    fn next(&mut self) -> Stereo {
        // Wait for 50 ms of actual samples, even if loading the game took
        // longer than that. Rebuild the same reserve after an underrun.
        let was_playing = self.playing;
        if !self.playing && self.rx.slots() >= self.prefill {
            self.playing = true;
        }
        let frame = if self.playing {
            self.rx.pop().ok()
        } else {
            None
        };
        self.playing = frame.is_some();
        if self.playing != was_playing || frame.as_ref().is_some_and(|f| f.transition) {
            self.from = self.last;
            self.remaining = self.fade;
        }
        let samples = frame.map_or([0.; 2], |f| f.samples);
        // Ramp across discontinuities for four milliseconds, including
        // callbacks where the queue ran dry partway through the block.
        self.last = if self.remaining > 0 {
            self.remaining -= 1;
            interpolate(
                self.from,
                samples,
                1. - self.remaining as f32 / self.fade as f32,
            )
        } else {
            samples
        };
        self.last
    }
}

impl Feed {
    fn push(&mut self, samples: Stereo) {
        // Never block video on a stalled device. Mark the first frame after
        // any discarded audio so the callback can smooth the join.
        self.transition = self
            .tx
            .push(Frame {
                samples,
                transition: self.transition,
            })
            .is_err();
    }

    fn silence(&mut self) {
        self.transition |= !self.silent;
        self.silent = true;
        for _ in 0..self.rate / 60 {
            self.push([0.; 2]);
        }
        self.previous = [0.; 2];
    }

    fn queue(&mut self, buffer: &AudioBuffer) {
        if buffer.samples.is_empty() || buffer.sample_rate == 0 {
            return;
        }
        self.transition |= self.silent;
        self.silent = false;
        // Aim for 40 ms just before the next video frame adds ~17 ms.
        // Smooth over callback jitter and limit pitch changes to ±0.5%.
        // A 60 Hz display pacing a 60.0988 Hz game needs about -0.16%.
        let queued = self.tx.buffer().capacity() - self.tx.slots();
        let error = queued as f64 / self.rate as f64 - 0.040;
        let target = (error * 0.25).clamp(-0.005, 0.005);
        self.correction += (target - self.correction) / 30.;
        let step = buffer.sample_rate as f64 / self.rate as f64 * (1. + self.correction);
        for sample in &buffer.samples {
            let next = [sample.left as f32 / 32768., sample.right as f32 / 32768.];
            while self.phase < 1. {
                self.push(interpolate(self.previous, next, self.phase as f32));
                self.phase += step;
            }
            self.phase -= 1.;
            self.previous = next;
        }
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: &StreamConfig,
    mut playback: Playback,
) -> Result<Stream, cpal::BuildStreamError> {
    let channels = config.channels as usize;
    device.build_output_stream(
        config,
        move |samples: &mut [T], _| {
            for frame in samples.chunks_exact_mut(channels) {
                let [l, r] = playback.next();
                frame.fill(T::from_sample(0.0));
                if channels == 1 {
                    frame[0] = T::from_sample((l + r) * 0.5)
                } else {
                    frame[0] = T::from_sample(l);
                    frame[1] = T::from_sample(r)
                }
            }
        },
        |e| eprintln!("Audio device error {e}"),
        None,
    )
}
impl Output {
    pub fn open() -> Result<Self, Box<dyn std::error::Error>> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no default output device")?;
        let spec = device.default_output_config()?;
        let config = spec.config();
        let rate = config.sample_rate.0;
        let (feed, playback) = pipeline(rate);
        let output = match spec.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &config, playback)?,
            SampleFormat::I16 => stream::<i16>(&device, &config, playback)?,
            SampleFormat::U16 => stream::<u16>(&device, &config, playback)?,
            SampleFormat::I32 => stream::<i32>(&device, &config, playback)?,
            f => return Err(format!("unsupported output format {f:?}").into()),
        };
        output.play()?;
        println!("Audio device {} at {rate} Hz", device.name()?);
        Ok(Self {
            _stream: output,
            feed,
        })
    }

    pub fn silence(&mut self) {
        self.feed.silence()
    }

    pub fn queue(&mut self, buffer: &AudioBuffer) {
        self.feed.queue(buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meru_interface::AudioSample;

    #[test]
    fn waits_for_real_audio_and_fades_after_underrun() {
        let (mut feed, mut playback) = pipeline(1000);
        for _ in 0..49 {
            feed.push([1., -1.]);
            assert_eq!(playback.next(), [0.; 2]);
        }
        feed.push([1., -1.]);
        for i in 1..=50 {
            let gain = i.min(4) as f32 / 4.;
            assert_eq!(playback.next(), [gain, -gain]);
        }
        for gain in [0.75, 0.5, 0.25, 0.] {
            assert_eq!(playback.next(), [gain, -gain]);
        }
        for _ in 0..49 {
            feed.push([-1., 1.]);
            assert_eq!(playback.next(), [0.; 2]);
        }
        feed.push([-1., 1.]);
        assert_eq!(playback.next(), [-0.25, 0.25]);
    }

    #[test]
    fn overflow_and_menu_silence_smooth_the_join() {
        let (mut feed, mut playback) = pipeline(1000);
        let capacity = feed.tx.slots();
        for _ in 0..capacity {
            feed.push([1.; 2]);
        }
        feed.push([-1.; 2]);
        assert!(feed.transition);
        for _ in 0..capacity {
            playback.next();
        }
        assert_eq!(playback.last, [1.; 2]);
        for _ in 0..4 {
            feed.push([-1.; 2]);
        }
        feed.silence();
        for level in [0.5, 0., -0.5, -1., -0.75, -0.5, -0.25, 0.] {
            assert_eq!(playback.next(), [level; 2]);
        }
    }

    #[test]
    fn scene_load_burst_survives_the_following_pause() {
        let (mut feed, mut playback) = pipeline(48000);
        // 50 ms queued, then a 100 ms burst before the game stops producing.
        let mut audio = AudioBuffer::new(32000, 2);
        audio.samples.resize(1600, AudioSample::new(4096, -4096));
        feed.queue(&audio);
        playback.next();
        audio.samples.resize(3200, AudioSample::new(4096, -4096));
        feed.queue(&audio);
        assert!(!feed.transition);
        for _ in 0..14 * 512 {
            assert!(playback.next()[0] > 0.);
        }
    }

    #[test]
    fn resampling_tracks_display_drift() {
        // A minute at 60 Hz would drain about 99 ms without correction.
        for rate in [44100, 48000] {
            let (mut feed, mut playback) = pipeline(rate);
            let mut audio = AudioBuffer::new(32000, 2);
            let mut produced = 0;
            for frame in 1..=3600 {
                let total = (frame as f64 * 32000. / 60.0988) as usize;
                audio
                    .samples
                    .resize(total - produced, AudioSample::new(1000, -1000));
                produced = total;
                feed.queue(&audio);
                for _ in 0..rate / 60 {
                    let [l, r] = playback.next();
                    if frame > 5 {
                        assert!(l > 0. && r < 0.);
                    }
                }
                assert!(feed.correction.abs() <= 0.005);
            }
            assert!(feed.correction < 0.);
            assert!(playback.rx.slots() > rate as usize / 50);
        }
    }
}
