//! VB-CABLE, Windows' virtual mic: ez-soundboard plays into its output end, "CABLE Input",
//! and call apps record from its other end, "CABLE Output". The app captures the user's
//! real mic itself and mixes it in, so Windows' "Listen to this device" stays untouched.
//!
//! Finding the cable and the feed (mic bus plus real mic, at the cable's rate) are plain
//! code, tested anywhere; the streams that run them are in `wasapi` (Windows only).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use super::mix::Mix;
use crate::mic_tap::{MicTap, MIC_RATE};
use crate::mixer::CHANNELS;
use crate::resample::ChunkResampler;

/// Where to get VB-CABLE.
pub const CABLE_URL: &str = "https://vb-audio.com/Cable/";
/// The name call apps show for the cable's recording end.
pub const CABLE_OUTPUT: &str = "CABLE Output";

/// The driver's name, which Windows keeps in brackets after a name the user gave.
const DRIVER: &str = "(VB-Audio Virtual Cable)";
/// Most real-mic samples that wait for the cable (about 85 ms).
const REAL_BACKLOG: usize = 4096 * CHANNELS;
/// Frames of the mic bus mixed at once when the cable runs at another rate.
const BLOCK_FRAMES: usize = 1024;

/// The name ez-soundboard gives the cable's recording end, what call apps list (#63).
pub const MIC_NAME: &str = super::DESCRIPTION;
/// The name ez-soundboard gives the cable's playback end, the one it plays into.
pub const FEED_NAME: &str = "ez-soundboard mic feed";

/// One end of VB-CABLE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CableEnd {
    /// What call apps record from: "CABLE Output", or [`MIC_NAME`] once tidied.
    Recording,
    /// What ez-soundboard plays into: "CABLE Input", or [`FEED_NAME`] once tidied.
    Playback,
    /// The 16-channel playback end, "CABLE In 16ch", which the tidy hides.
    Extra,
}

/// Which end of the cable a device is, from the name Windows shows for it ("<name>
/// (VB-Audio Virtual Cable)"). `None`: another device, or an end the user renamed.
pub fn cable_end(name: &str) -> Option<CableEnd> {
    let own = name.strip_suffix(DRIVER)?.trim_end();
    match own {
        "CABLE Output" | MIC_NAME => Some(CableEnd::Recording),
        "CABLE Input" | FEED_NAME => Some(CableEnd::Playback),
        n if n.starts_with("CABLE In 16ch") => Some(CableEnd::Extra),
        _ => None,
    }
}

/// An audio device as Windows lists it, for the tidy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// Windows' id for it.
    pub id: String,
    /// The name Windows shows ("<name> (<driver>)").
    pub name: String,
    /// Whether it is already hidden (disabled).
    pub hidden: bool,
}

/// One change the tidy makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TidyStep {
    /// Give the device `id` the name `to`.
    Rename { id: String, to: &'static str },
    /// Hide the device `id`.
    Hide { id: String },
}

/// What the tidy changes among `endpoints`: the cable's ends get [`MIC_NAME`] and
/// [`FEED_NAME`], its 16-channel end is hidden. Empty: already tidied (or no cable).
pub fn tidy_steps(endpoints: &[Endpoint]) -> Vec<TidyStep> {
    let own = |n: &str| n.strip_suffix(DRIVER).unwrap_or(n).trim_end().to_string();
    endpoints
        .iter()
        .filter_map(|e| {
            let id = e.id.clone();
            match cable_end(&e.name)? {
                CableEnd::Recording if own(&e.name) != MIC_NAME => {
                    Some(TidyStep::Rename { id, to: MIC_NAME })
                }
                CableEnd::Playback if own(&e.name) != FEED_NAME => {
                    Some(TidyStep::Rename { id, to: FEED_NAME })
                }
                CableEnd::Extra if !e.hidden => Some(TidyStep::Hide { id }),
                _ => None,
            }
        })
        .collect()
}

/// Whether the cable still needs the tidy, from the names of the devices the app sees
/// (active ones only, so a hidden 16-channel end isn't among them).
pub fn needs_tidy(names: &[String]) -> bool {
    let endpoints: Vec<Endpoint> = names
        .iter()
        .map(|n| Endpoint {
            id: n.clone(),
            name: n.clone(),
            hidden: false,
        })
        .collect();
    !tidy_steps(&endpoints).is_empty()
}

/// The output to play into, from the names of the output devices: the cable's playback
/// end ("CABLE Input" or [`FEED_NAME`]), else any other output of the VB-Audio Virtual
/// Cable driver (renamed by the user), the 16-channel one last. `None`: VB-CABLE isn't
/// installed.
pub fn find_cable(outputs: &[String]) -> Option<String> {
    let driver = |n: &&String| n.ends_with(DRIVER);
    outputs
        .iter()
        .find(|n| cable_end(n) == Some(CableEnd::Playback) || n.starts_with("CABLE Input"))
        .or_else(|| {
            outputs
                .iter()
                .filter(driver)
                .find(|n| cable_end(n) != Some(CableEnd::Extra))
        })
        .or_else(|| outputs.iter().find(driver))
        .cloned()
}

/// The real mic to capture, from the default recording device's name: none when that is
/// the cable's own recording end, which would play the cable back into itself.
pub fn real_mic_to_capture(default: Option<String>) -> Option<String> {
    default.filter(|n| {
        cable_end(n) != Some(CableEnd::Recording)
            && !n.starts_with(CABLE_OUTPUT)
            && !n.starts_with(MIC_NAME)
            && !n.ends_with(DRIVER)
    })
}

/// The id of the cable's recording end ("CABLE Output" or [`MIC_NAME`]) among Windows'
/// `endpoints`, the device the app makes the default mic (#62). Hidden ones don't count.
pub fn cable_mic(endpoints: &[Endpoint]) -> Option<&str> {
    endpoints
        .iter()
        .find(|e| !e.hidden && cable_end(&e.name) == Some(CableEnd::Recording))
        .map(|e| e.id.as_str())
}

/// The real mic to capture from the recording devices `inputs`: the default one when it is
/// real; when the default is the cable (the usual VB-CABLE setup), the `last` real mic
/// still plugged in, else the first input that isn't the cable. `None`: only the cable.
pub fn choose_real_mic(
    default: Option<&str>,
    inputs: &[String],
    last: Option<&str>,
) -> Option<String> {
    let real = |n: &str| real_mic_to_capture(Some(n.to_string()));
    if let Some(d) = default.and_then(real) {
        return Some(d);
    }
    last.and_then(real)
        .filter(|l| inputs.contains(l))
        .or_else(|| inputs.iter().find_map(|n| real(n)))
}

/// The real mic remembered in the file at `path` (see [`remember_mic`]), if any.
pub fn remembered_mic(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let name = text.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Remembers `name` as the last real mic, for a later run whose default is the cable.
pub fn remember_mic(path: &std::path::Path, name: &str) -> std::io::Result<()> {
    ezsb_core::config::save_text(path, name)
}

/// The file that remembers the last real mic, beside the config's mic state file.
pub fn real_mic_path(state: &std::path::Path) -> std::path::PathBuf {
    state.with_file_name("real-mic.txt")
}

/// The real mic's samples on their way to the cable: stereo at [`MIC_RATE`], a short
/// backlog. The capture stream pushes, the feed takes.
#[derive(Clone)]
pub struct RealMic {
    inner: Arc<Mutex<RealInner>>,
}

struct RealInner {
    channels: usize,
    resampler: ChunkResampler,
    backlog: Arc<Mutex<VecDeque<f32>>>,
}

impl RealMic {
    /// Adds captured samples (interleaved, at the rate and channels the feed was told).
    pub fn push(&self, data: &[f32]) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let stereo = to_stereo(data, inner.channels);
        let converted = inner.resampler.push(&stereo);
        let mut backlog = inner.backlog.lock().unwrap_or_else(|e| e.into_inner());
        backlog.extend(converted);
        let excess = backlog.len().saturating_sub(REAL_BACKLOG);
        backlog.drain(..excess);
    }
}

/// Interleaved frames of `channels` channels as stereo: mono on both sides, the first two
/// of more.
fn to_stereo(data: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => data.iter().flat_map(|&s| [s, s]).collect(),
        2 => data.to_vec(),
        n => data.chunks_exact(n).flat_map(|f| [f[0], f[1]]).collect(),
    }
}

/// What the cable plays: the mic bus from a [`MicTap`] with the real mic added (faded out
/// while a sound plays, with that option on), stereo at the cable's rate.
pub struct CableFeed {
    tap: MicTap,
    mix: Mix,
    real: Arc<Mutex<VecDeque<f32>>>,
    /// From the mic rate to the cable's; `None` when they match.
    resampler: Option<ChunkResampler>,
    /// Converted samples not yet played.
    pending: VecDeque<f32>,
}

impl CableFeed {
    /// A feed from `tap` for a cable that runs at `rate`.
    pub fn new(tap: MicTap, rate: u32) -> CableFeed {
        CableFeed {
            tap,
            mix: Mix::default(),
            real: Arc::default(),
            resampler: (rate != MIC_RATE).then(|| ChunkResampler::new(MIC_RATE, rate)),
            pending: VecDeque::new(),
        }
    }

    /// The handle the real mic's capture pushes into, for a mic at `rate` with `channels`.
    pub fn real_mic(&self, rate: u32, channels: usize) -> RealMic {
        RealMic {
            inner: Arc::new(Mutex::new(RealInner {
                channels,
                resampler: ChunkResampler::new(rate, MIC_RATE),
                backlog: self.real.clone(),
            })),
        }
    }

    /// Fills `out` (stereo, interleaved, at the cable's rate).
    pub fn fill(&mut self, out: &mut [f32]) {
        let Some(resampler) = &mut self.resampler else {
            mix_into(&self.tap, &self.real, &mut self.mix, out.len());
            out.copy_from_slice(&self.mix.buffer);
            return;
        };
        while self.pending.len() < out.len() {
            mix_into(
                &self.tap,
                &self.real,
                &mut self.mix,
                BLOCK_FRAMES * CHANNELS,
            );
            self.pending.extend(resampler.push(&self.mix.buffer));
        }
        let n = out.len();
        for (o, s) in out.iter_mut().zip(self.pending.drain(..n)) {
            *o = s.clamp(-1.0, 1.0);
        }
    }
}

/// `samples` of the mic bus with the real mic added, clamped, in `mix.buffer`.
fn mix_into(tap: &MicTap, real: &Mutex<VecDeque<f32>>, mix: &mut Mix, samples: usize) {
    mix.buffer.resize(samples, 0.0);
    let voice = tap.pull(&mut mix.buffer).voice;
    {
        let mut real = real.lock().unwrap_or_else(|e| e.into_inner());
        let n = real.len().min(mix.buffer.len()) / CHANNELS * CHANNELS;
        mix.add_voice(real.drain(..n), voice);
    }
    for s in &mut mix.buffer {
        *s = s.clamp(-1.0, 1.0);
    }
}

/// The capture and output streams run these on their own threads.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<RealMic>();
    send::<CableFeed>();
};
