//! Pull the mounted world's stereo mix on the default Linux device.
#![forbid(unsafe_code)]

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
use exact_game_host::{AudioPull, MobileAudioController, MobileAudioStream, Refusal};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(super) fn controller(pull: Arc<dyn AudioPull>) -> MobileAudioController {
    let mut unavailable = false;
    let mut output = MobileAudioController::new(pull, move |pull| match open(pull) {
        Ok(device) => {
            unavailable = false;
            Ok(Some(Box::new(device)))
        }
        Err(error) => {
            if !unavailable {
                eprintln!("Game audio unavailable. {}. Retrying.", error.0);
                unavailable = true;
            }
            Err(error)
        }
    });
    output.set_foreground(true);
    output
}

struct Device {
    stream: cpal::Stream,
    rate: u32,
    lost: Arc<AtomicBool>,
}

fn refused(e: cpal::Error) -> Refusal {
    Refusal(e.to_string())
}

fn open(mix: Arc<dyn AudioPull>) -> Result<Device, Refusal> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| Refusal("No default output".into()))?;
    let config = device.default_output_config().map_err(refused)?;
    if config.channels() != 2 {
        return Err(Refusal("Select a stereo output".into()));
    }
    match config.sample_format() {
        SampleFormat::F32 => build::<f32>(device, config, mix),
        SampleFormat::I16 => build::<i16>(device, config, mix),
        other => Err(Refusal(format!("Unsupported sample format {other}"))),
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: cpal::Device,
    config: cpal::SupportedStreamConfig,
    mix: Arc<dyn AudioPull>,
) -> Result<Device, Refusal> {
    let rate = config.sample_rate();
    let lost = Arc::new(AtomicBool::new(false));
    let disconnected = lost.clone();
    let stream = device
        .build_output_stream(
            config.config(),
            move |buffer: &mut [T], _| fill(mix.as_ref(), rate, buffer),
            move |e| {
                if !matches!(e.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                    disconnected.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .map_err(refused)?;
    Ok(Device { stream, rate, lost })
}

pub(super) fn fill<T: FromSample<f32>>(mix: &dyn AudioPull, rate: u32, output: &mut [T]) {
    // Keep scratch space independent of the driver's period size.
    let mut samples = [0f32; 1024];
    for chunk in output.chunks_mut(samples.len()) {
        let audio = &mut samples[..chunk.len()];
        mix.render_interleaved_realtime(audio, rate);
        for (out, sample) in chunk.iter_mut().zip(audio) {
            *out = T::from_sample_(*sample);
        }
    }
}

impl MobileAudioStream for Device {
    fn sample_rate_hz(&self) -> u32 {
        self.rate
    }
    fn request_start(&mut self) -> Result<(), Refusal> {
        self.stream.play().map_err(refused)
    }
    fn request_pause(&mut self) -> Result<(), Refusal> {
        self.stream.pause().map_err(refused)
    }
    fn request_stop(&mut self) -> Result<(), Refusal> {
        self.request_pause()
    }
    fn is_disconnected(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
}
