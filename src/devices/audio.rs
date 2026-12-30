//! Sends the output of the emulated sound chip to the speakers.
use cpal::{
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use meru_interface::AudioBuffer;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

type Stereo = [f32; 2];
pub struct Output {
    _stream: Stream,
    tx: SyncSender<Stereo>,
    rate: u32,
    phase: u32,
    previous: Stereo,
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: &StreamConfig,
    rx: Receiver<Stereo>,
) -> Result<Stream, cpal::BuildStreamError> {
    let channels = config.channels as usize;
    device.build_output_stream(
        config,
        move |samples: &mut [T], _| {
            for frame in samples.chunks_exact_mut(channels) {
                let [l, r] = rx.try_recv().unwrap_or_default();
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
        let (tx, rx) = sync_channel((rate / 8) as usize);
        for _ in 0..rate / 20 {
            tx.try_send([0.; 2])?
        }
        let output = match spec.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &config, rx)?,
            SampleFormat::I16 => stream::<i16>(&device, &config, rx)?,
            SampleFormat::U16 => stream::<u16>(&device, &config, rx)?,
            SampleFormat::I32 => stream::<i32>(&device, &config, rx)?,
            f => return Err(format!("unsupported output format {f:?}").into()),
        };
        output.play()?;
        println!("Audio device {} at {rate} Hz", device.name()?);
        Ok(Self {
            _stream: output,
            tx,
            rate,
            phase: 0,
            previous: [0.; 2],
        })
    }
    /// Keep the queue as full as it is, for one frame without sound.
    pub fn silence(&mut self) {
        for _ in 0..self.rate / 60 {
            let _ = self.tx.try_send([0.; 2]);
        }
        self.previous = [0.; 2]
    }
    // Carry phase between frames. The DSP runs independently of the host sample rate.
    pub fn queue(&mut self, buffer: &AudioBuffer) {
        for sample in &buffer.samples {
            let next = [sample.left as f32 / 32768., sample.right as f32 / 32768.];
            while self.phase < self.rate {
                let t = self.phase as f32 / self.rate as f32;
                let pair =
                    std::array::from_fn(|i| self.previous[i] + t * (next[i] - self.previous[i]));
                let _ = self.tx.try_send(pair);
                self.phase += buffer.sample_rate;
            }
            self.phase -= self.rate;
            self.previous = next;
        }
    }
}
