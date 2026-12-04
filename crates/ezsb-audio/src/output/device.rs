//! A real output device, through cpal: the system's default or one chosen by name.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use super::{device_missing, Output, OutputError, Running};
use crate::mixer::{Mixer, CHANNELS};

/// Most frames rendered at once; a bigger device buffer is filled in several renders.
const MAX_FRAMES: usize = 4096;

/// An output device of the default host (ALSA on Linux, WASAPI on Windows): the default
/// one unless another is chosen with [`Output::set_device`].
#[derive(Default)]
pub struct DeviceOutput {
    device: Option<String>,
}

impl DeviceOutput {
    /// The default device; it is looked up each time the output opens.
    pub fn new() -> DeviceOutput {
        DeviceOutput::default()
    }

    fn find_device(&self, host: &cpal::Host) -> Result<cpal::Device, OutputError> {
        let Some(name) = &self.device else {
            return host
                .default_output_device()
                .ok_or_else(|| OutputError::new("no audio output device found"));
        };
        host.output_devices()
            .map_err(|e| OutputError::new(format!("can't list the audio outputs: {e}")))?
            .find(|d| d.to_string() == *name)
            .ok_or_else(|| device_missing(name))
    }
}

struct DeviceRunning {
    rate: u32,
    _stream: cpal::Stream,
}

impl Running for DeviceRunning {
    fn rate(&self) -> u32 {
        self.rate
    }
}

impl Output for DeviceOutput {
    fn open(&mut self, mut mixer: Mixer) -> Result<Box<dyn Running>, OutputError> {
        let host = cpal::default_host();
        let device = self.find_device(&host)?;
        let supported = device
            .default_output_config()
            .map_err(|e| OutputError::new(format!("the audio output can't be used: {e}")))?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.config();
        mixer.set_rate(config.sample_rate);
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, mixer),
            SampleFormat::F64 => build::<f64>(&device, config, mixer),
            SampleFormat::I16 => build::<i16>(&device, config, mixer),
            SampleFormat::I32 => build::<i32>(&device, config, mixer),
            SampleFormat::U16 => build::<u16>(&device, config, mixer),
            SampleFormat::U8 => build::<u8>(&device, config, mixer),
            other => Err(OutputError::new(format!(
                "the audio output's sample format {other} is not supported"
            ))),
        }?;
        stream
            .play()
            .map_err(|e| OutputError::new(format!("the audio output didn't start: {e}")))?;
        Ok(Box::new(DeviceRunning {
            rate: config.sample_rate,
            _stream: stream,
        }))
    }

    fn devices(&self) -> Vec<String> {
        let Ok(devices) = cpal::default_host().output_devices() else {
            return Vec::new();
        };
        unique_names(devices.map(|d| d.to_string()))
    }

    fn set_device(&mut self, name: Option<String>) {
        self.device = name;
    }
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut mixer: Mixer,
) -> Result<cpal::Stream, OutputError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let mut local = vec![0.0f32; MAX_FRAMES * CHANNELS];
    let mut mic = local.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                for out in data.chunks_mut(MAX_FRAMES * channels) {
                    let frames = out.len() / channels;
                    let (l, m) = (
                        &mut local[..frames * CHANNELS],
                        &mut mic[..frames * CHANNELS],
                    );
                    mixer.render(l, m);
                    write_frames(out, channels, l);
                }
            },
            |e| eprintln!("ez-soundboard: audio output: {e}"),
            None,
        )
        .map_err(|e| OutputError::new(format!("the audio output can't be opened: {e}")))
}

/// Each name once, in the order first seen: two devices with one name can't be told
/// apart by name, and choosing that name opens the first.
fn unique_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names
        .into_iter()
        .filter(|n| seen.insert(n.clone()))
        .collect()
}

/// Writes stereo frames into a device buffer of `channels` channels: mono gets the
/// average, extra channels silence.
pub(crate) fn write_frames<T: SizedSample + FromSample<f32>>(
    out: &mut [T],
    channels: usize,
    stereo: &[f32],
) {
    for (frame, lr) in out
        .chunks_mut(channels)
        .zip(stereo.as_chunks::<CHANNELS>().0)
    {
        if channels == 1 {
            frame[0] = T::from_sample((lr[0] + lr[1]) * 0.5);
            continue;
        }
        for (i, s) in frame.iter_mut().enumerate() {
            *s = T::from_sample(if i < CHANNELS { lr[i] } else { 0.0 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_maps_onto_mono_and_surround_devices() {
        let stereo = [0.5, 0.25, -1.0, 1.0];
        let mut mono = [0.0f32; 2];
        write_frames(&mut mono, 1, &stereo);
        assert_eq!(mono, [0.375, 0.0]);
        let mut six = [9.0f32; 12];
        write_frames(&mut six, 6, &stereo);
        assert_eq!(six[..6], [0.5, 0.25, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(six[6..], [-1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn duplicate_names_anywhere_appear_once_in_first_seen_order() {
        let names = ["HDMI", "Speakers", "HDMI", "USB", "Speakers", "HDMI"].map(String::from);
        assert_eq!(unique_names(names), ["HDMI", "Speakers", "USB"]);
        assert!(unique_names(Vec::new()).is_empty());
    }
}
