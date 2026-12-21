//! Microphones and speakers, through cpal. On Linux that's PulseAudio (which
//! PipeWire also provides), falling back to ALSA; on Windows, WASAPI.
//!
//! Audio arrives in the device's own format and rate and leaves here as 48 kHz
//! mono f32 in a shared queue, and the other way round for playback.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use cpal::{
    BufferSize, Device, FromSample, I24, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    U24,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use serde::Serialize;

use super::dsp::{RATE, Resampler};

/// Samples waiting to be processed or played.
pub type Queue = Arc<Mutex<VecDeque<f32>>>;

#[derive(Serialize, Clone, Debug, Default)]
pub struct DeviceList {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
}

fn name(device: &Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| device.to_string())
}

pub fn list() -> DeviceList {
    let host = cpal::default_host();
    let names = |devices: Result<_, _>| -> Vec<String> {
        let mut out: Vec<String> = match devices {
            Ok(iter) => Iterator::map(iter, |d: Device| name(&d)).collect(),
            Err(_) => Vec::new(),
        };
        out.dedup();
        out
    };
    DeviceList {
        inputs: names(host.input_devices()),
        outputs: names(host.output_devices()),
        default_input: host.default_input_device().map(|d| name(&d)),
        default_output: host.default_output_device().map(|d| name(&d)),
    }
}

fn find(input: bool, wanted: Option<&str>) -> Option<Device> {
    let host = cpal::default_host();
    if let Some(wanted) = wanted {
        let devices = if input {
            host.input_devices()
        } else {
            host.output_devices()
        };
        if let Some(d) = devices
            .ok()
            .and_then(|mut it| it.find(|d| name(d) == wanted))
        {
            return Some(d);
        }
    }
    if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
}

/// Picks 48 kHz if the device can do it (no conversion needed), otherwise its
/// usual rate.
fn pick_config(device: &Device, input: bool) -> anyhow::Result<(StreamConfig, SampleFormat)> {
    let default = if input {
        device.default_input_config()?
    } else {
        device.default_output_config()?
    };
    let ranges: Vec<_> = if input {
        device.supported_input_configs()?.collect()
    } else {
        device.supported_output_configs()?.collect()
    };
    // Best: 32-bit float at 48 kHz (no conversion on our side). PulseAudio
    // and PipeWire offer it for any device. Then the device's own format at
    // 48 kHz, then whatever it prefers.
    let fits = |r: &&cpal::SupportedStreamConfigRange, format: SampleFormat| {
        r.sample_format() == format
            && r.channels() == default.channels()
            && r.min_sample_rate() <= RATE
            && r.max_sample_rate() >= RATE
    };
    let at_48k = ranges
        .iter()
        .find(|r| fits(r, SampleFormat::F32))
        .or_else(|| ranges.iter().find(|r| fits(r, default.sample_format())));
    let chosen = at_48k.map(|r| r.with_sample_rate(RATE)).unwrap_or(default);
    Ok((chosen.config(), chosen.sample_format()))
}

/// Asks for audio in small chunks (otherwise PulseAudio may hand the mic
/// over in pieces of up to two seconds). Some drivers refuse a fixed size;
/// then the device's own default is used.
fn with_small_buffer(
    config: &StreamConfig,
    ms: u32,
    build: impl Fn(&StreamConfig) -> anyhow::Result<Stream>,
) -> anyhow::Result<Stream> {
    let mut small = *config;
    small.buffer_size = BufferSize::Fixed(config.sample_rate * ms / 1000);
    build(&small).or_else(|_| build(config))
}

/// Runs `$build` with the Rust sample type that matches `$format`.
macro_rules! any_format {
    ($format:expr, |$t:ident| $build:expr, $what:literal) => {
        match $format {
            SampleFormat::F32 => {
                type $t = f32;
                $build
            }
            SampleFormat::F64 => {
                type $t = f64;
                $build
            }
            SampleFormat::I8 => {
                type $t = i8;
                $build
            }
            SampleFormat::I16 => {
                type $t = i16;
                $build
            }
            SampleFormat::I24 => {
                type $t = I24;
                $build
            }
            SampleFormat::I32 => {
                type $t = i32;
                $build
            }
            SampleFormat::I64 => {
                type $t = i64;
                $build
            }
            SampleFormat::U8 => {
                type $t = u8;
                $build
            }
            SampleFormat::U16 => {
                type $t = u16;
                $build
            }
            SampleFormat::U24 => {
                type $t = U24;
                $build
            }
            SampleFormat::U32 => {
                type $t = u32;
                $build
            }
            SampleFormat::U64 => {
                type $t = u64;
                $build
            }
            other => Err(anyhow::anyhow!(
                concat!("The ", $what, " use a format WIRED can't read yet ({})."),
                other
            )),
        }
    };
}

/// Starts recording. Mono 48 kHz samples go into `queue`.
pub fn open_input(wanted: Option<&str>, queue: Queue) -> anyhow::Result<(Stream, String)> {
    let device = find(true, wanted).ok_or_else(|| anyhow::anyhow!("No microphone found."))?;
    let (config, format) = pick_config(&device, true)?;
    let stream = with_small_buffer(&config, 10, |c| {
        any_format!(
            format,
            |T| input_stream::<T>(&device, c, queue.clone()),
            "microphone"
        )
    })?;
    stream.play()?;
    Ok((stream, name(&device)))
}

fn input_stream<T>(device: &Device, config: &StreamConfig, queue: Queue) -> anyhow::Result<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    let mut resampler = Resampler::new(config.sample_rate, RATE);
    let mut mono = Vec::new();
    let mut out = Vec::new();
    let stream = device.build_input_stream::<T, _, _>(
        *config,
        move |data: &[T], _| {
            mono.clear();
            for frame in data.chunks(channels) {
                let sum: f32 = frame.iter().map(|s| f32::from_sample(*s)).sum();
                mono.push(sum / channels as f32);
            }
            out.clear();
            resampler.process(&mono, &mut out);
            if let Ok(mut q) = queue.lock() {
                q.extend(out.iter().copied());
                // Never hold more than half a second; something is stuck.
                let extra = q.len().saturating_sub(RATE as usize / 2);
                q.drain(..extra);
            }
        },
        |e| eprintln!("microphone: {e}"),
        None,
    )?;
    Ok(stream)
}

/// Starts playback. Mono 48 kHz samples are taken from `queue`; silence when
/// it runs dry.
pub fn open_output(wanted: Option<&str>, queue: Queue) -> anyhow::Result<(Stream, String)> {
    let device =
        find(false, wanted).ok_or_else(|| anyhow::anyhow!("No speakers or headphones found."))?;
    let (config, format) = pick_config(&device, false)?;
    let stream = with_small_buffer(&config, 20, |c| {
        any_format!(
            format,
            |T| output_stream::<T>(&device, c, queue.clone()),
            "speakers"
        )
    })?;
    stream.play()?;
    Ok((stream, name(&device)))
}

fn output_stream<T>(device: &Device, config: &StreamConfig, queue: Queue) -> anyhow::Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels.max(1) as usize;
    let mut resampler = Resampler::new(RATE, config.sample_rate);
    let mut pending: VecDeque<f32> = VecDeque::new();
    let mut chunk = Vec::new();
    let mut converted = Vec::new();
    let stream = device.build_output_stream::<T, _, _>(
        *config,
        move |data: &mut [T], _| {
            let frames = data.len() / channels;
            // Convert just enough 48 kHz audio to fill this request.
            while pending.len() < frames {
                chunk.clear();
                if let Ok(mut q) = queue.lock() {
                    let n = q.len().min(480);
                    chunk.extend(q.drain(..n));
                }
                if chunk.is_empty() {
                    break;
                }
                converted.clear();
                resampler.process(&chunk, &mut converted);
                pending.extend(converted.iter().copied());
            }
            for frame in data.chunks_mut(channels) {
                let s = pending.pop_front().unwrap_or(0.0);
                for out in frame {
                    *out = T::from_sample(s);
                }
            }
        },
        |e| eprintln!("speakers: {e}"),
        None,
    )?;
    Ok(stream)
}
