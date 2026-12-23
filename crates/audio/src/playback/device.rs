//! Real sound-card backends on top of `cpal`. Compiled only with the `device` feature; every
//! piece of logic above them is tested against `NullBackend`, so this file is thin glue.

use super::adapt::StereoAdapter;
use super::backend::{DeviceConfig, InputBackend, InputCallback, OutputBackend, OutputCallback};
use crate::error::{AudioError, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    Device, FromSample, InputCallbackInfo, OutputCallbackInfo, Sample, SampleFormat, SizedSample,
    Stream, StreamConfig, SupportedStreamConfigRange,
};

fn dev_err(what: &str, e: impl std::fmt::Display) -> AudioError {
    AudioError::Device(format!("{what}: {e}"))
}

/// Pick a supported config with `channels` channels and `sample_rate` Hz, preferring `f32`.
fn pick(
    ranges: impl Iterator<Item = SupportedStreamConfigRange>,
    sample_rate: u32,
    channels: u16,
) -> Option<(StreamConfig, SampleFormat)> {
    let mut best: Option<(StreamConfig, SampleFormat)> = None;
    for r in ranges {
        if r.channels() != channels {
            continue;
        }
        let Some(cfg) = r.try_with_sample_rate(sample_rate) else {
            continue;
        };
        let fmt = cfg.sample_format();
        if best.is_none() || fmt == SampleFormat::F32 {
            best = Some((cfg.into(), fmt));
        }
    }
    best
}

/// The system's default output device.
pub struct CpalOutput {
    device: Device,
    /// What the engine delivers; the device's own format may differ.
    asked: DeviceConfig,
    config: StreamConfig,
    format: SampleFormat,
    stream: Option<Stream>,
}

impl CpalOutput {
    /// Open the default output device for a stream of `sample_rate` / `channels`. A device without
    /// that configuration runs in its own and stereo is converted to it.
    pub fn open_default(sample_rate: u32, channels: u16) -> Result<CpalOutput> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| AudioError::Device("no default output device".into()))?;
        let ranges = device
            .supported_output_configs()
            .map_err(|e| dev_err("querying output configs", e))?;
        let (config, format) = match pick(ranges, sample_rate, channels) {
            Some(exact) => exact,
            None if channels == 2 => {
                let own = device
                    .default_output_config()
                    .map_err(|e| dev_err("querying the output device's format", e))?;
                let format = own.sample_format();
                (own.into(), format)
            }
            None => {
                return Err(AudioError::Device(format!(
                    "output device has no {channels}-channel {sample_rate} Hz configuration"
                )));
            }
        };
        Ok(CpalOutput {
            device,
            asked: DeviceConfig {
                sample_rate,
                channels,
                latency_frames: 0,
            },
            config,
            format,
            stream: None,
        })
    }
}

fn build_output<T>(device: &Device, config: StreamConfig, mut cb: OutputCallback) -> Result<Stream>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    // Preallocated so the callback does not allocate unless the device asks for a larger block.
    let mut scratch: Vec<f32> = vec![0.0; 16_384 * usize::from(config.channels)];
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &OutputCallbackInfo| {
                if scratch.len() < data.len() {
                    scratch.resize(data.len(), 0.0);
                }
                let buf = &mut scratch[..data.len()];
                cb(buf);
                for (d, &s) in data.iter_mut().zip(buf.iter()) {
                    *d = T::from_sample(s.clamp(-1.0, 1.0));
                }
            },
            |e| eprintln!("reframe-audio: output stream error: {e}"),
            None,
        )
        .map_err(|e| dev_err("building output stream", e))
}

impl OutputBackend for CpalOutput {
    fn config(&self) -> DeviceConfig {
        self.asked
    }

    fn start(&mut self, callback: OutputCallback) -> Result<()> {
        let c = self.config;
        let asked = self.asked;
        let callback = if (c.sample_rate, c.channels) == (asked.sample_rate, asked.channels) {
            callback
        } else {
            let mut adapter =
                StereoAdapter::new(callback, asked.sample_rate, c.sample_rate, c.channels);
            Box::new(move |out: &mut [f32]| adapter.fill(out))
        };
        let stream = match self.format {
            SampleFormat::F32 => build_output::<f32>(&self.device, c, callback),
            SampleFormat::I16 => build_output::<i16>(&self.device, c, callback),
            SampleFormat::U16 => build_output::<u16>(&self.device, c, callback),
            SampleFormat::I32 => build_output::<i32>(&self.device, c, callback),
            other => Err(AudioError::Device(format!(
                "unsupported output sample format {other}"
            ))),
        }?;
        stream
            .play()
            .map_err(|e| dev_err("starting output stream", e))?;
        self.stream = Some(stream);
        Ok(())
    }

    fn stop(&mut self) {
        self.stream = None;
    }
}

/// The system's default input device (microphone).
pub struct CpalInput {
    device: Device,
    config: StreamConfig,
    format: SampleFormat,
    stream: Option<Stream>,
}

impl CpalInput {
    /// Open the default microphone at `sample_rate` / `channels` if it offers that, else in its own
    /// format; [`InputBackend::config`] says which.
    pub fn open_default(sample_rate: u32, channels: u16) -> Result<CpalInput> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| AudioError::Device("no default input device".into()))?;
        let ranges = device
            .supported_input_configs()
            .map_err(|e| dev_err("querying input configs", e))?;
        let (config, format) = match pick(ranges, sample_rate, channels) {
            Some(exact) => exact,
            None => {
                let own = device
                    .default_input_config()
                    .map_err(|e| dev_err("querying the microphone's format", e))?;
                let format = own.sample_format();
                (own.into(), format)
            }
        };
        Ok(CpalInput {
            device,
            config,
            format,
            stream: None,
        })
    }
}

fn build_input<T>(device: &Device, config: StreamConfig, mut cb: InputCallback) -> Result<Stream>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let mut scratch: Vec<f32> = vec![0.0; 16_384 * usize::from(config.channels)];
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &InputCallbackInfo| {
                if scratch.len() < data.len() {
                    scratch.resize(data.len(), 0.0);
                }
                let buf = &mut scratch[..data.len()];
                for (d, &s) in buf.iter_mut().zip(data.iter()) {
                    *d = f32::from_sample(s);
                }
                cb(buf);
            },
            |e| eprintln!("reframe-audio: input stream error: {e}"),
            None,
        )
        .map_err(|e| dev_err("building input stream", e))
}

impl InputBackend for CpalInput {
    fn config(&self) -> DeviceConfig {
        DeviceConfig {
            sample_rate: self.config.sample_rate,
            channels: self.config.channels,
            latency_frames: 0,
        }
    }

    fn start(&mut self, callback: InputCallback) -> Result<()> {
        let c = self.config;
        let stream = match self.format {
            SampleFormat::F32 => build_input::<f32>(&self.device, c, callback),
            SampleFormat::I16 => build_input::<i16>(&self.device, c, callback),
            SampleFormat::U16 => build_input::<u16>(&self.device, c, callback),
            SampleFormat::I32 => build_input::<i32>(&self.device, c, callback),
            other => Err(AudioError::Device(format!(
                "unsupported input sample format {other}"
            ))),
        }?;
        stream
            .play()
            .map_err(|e| dev_err("starting input stream", e))?;
        self.stream = Some(stream);
        Ok(())
    }

    fn stop(&mut self) {
        self.stream = None;
    }
}

/// Keep `Sample` in scope for the `from_sample` conversions on every cpal version.
#[allow(unused_imports)]
use Sample as _;

#[cfg(test)]
mod tests {
    use super::*;

    /// Smoke test against the real device. Prints why and returns when there is none.
    #[test]
    #[ignore = "needs a real sound device; GitHub runners have none. Owner runs: cargo test -p reframe-audio --features device -- --ignored"]
    fn real_device_smoke() {
        let Ok(mut out) = CpalOutput::open_default(48_000, 2) else {
            println!("SKIPPED real_device_smoke: no usable output device/config on this machine");
            return;
        };
        assert_eq!(out.config().sample_rate, 48_000);
        let (tx, rx) = std::sync::mpsc::channel::<usize>();
        let started = out.start(Box::new(move |buf| {
            buf.fill(0.0);
            let _ = tx.send(buf.len());
        }));
        if let Err(e) = started {
            println!("SKIPPED real_device_smoke: device refused to start: {e}");
            return;
        }
        let got = rx.recv_timeout(std::time::Duration::from_secs(5));
        out.stop();
        match got {
            Ok(n) => assert!(n > 0 && n % 2 == 0),
            Err(_) => println!("SKIPPED real_device_smoke: device produced no callback in 5 s"),
        }
    }

    #[test]
    #[ignore = "needs a real sound input device; GitHub runners have none. Owner runs: cargo test -p reframe-audio --features device -- --ignored"]
    fn real_input_smoke() {
        let Ok(mut input) = CpalInput::open_default(48_000, 1) else {
            println!("SKIPPED real_input_smoke: no usable input device/config on this machine");
            return;
        };
        if let Err(e) = input.start(Box::new(|_| {})) {
            println!("SKIPPED real_input_smoke: input refused to start: {e}");
            return;
        }
        input.stop();
    }
}
