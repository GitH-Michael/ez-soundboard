//! The hand-over from the mixer's mic bus to the virtual mic. The mixer runs on the output's
//! clock and the virtual mic on PipeWire's, so the mic bus waits here in a short backlog,
//! at [`MIC_RATE`] whatever rate the output runs at.
//!
//! It also says, with each pull, whether the user's real mic goes in with what it hands
//! out: with "mute my mic while a sound plays" on, not while a sound plays nor while the
//! last of one still waits here.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::mixer::CHANNELS;

/// Frames per second of what the tap hands out.
pub const MIC_RATE: u32 = 48_000;

/// Most frames that wait; older ones are dropped, so a stalled reader never hears old sound
/// late.
const BACKLOG_FRAMES: usize = MIC_RATE as usize / 4;

/// A shared handle on the mic bus backlog: the engine's mixer pushes, the virtual mic pulls.
#[derive(Clone, Default)]
pub struct MicTap {
    inner: Arc<Mutex<Backlog>>,
}

#[derive(Default)]
struct Backlog {
    samples: VecDeque<f32>,
    /// Position between the last two input frames, for resampling (0..1).
    phase: f64,
    /// The last input frame, the left end of the next interpolation.
    last: [f32; CHANNELS],
    /// Mute the real mic while a sound plays.
    mute_voice: bool,
    /// The last buffer pushed was rendered while a sound played.
    playing: bool,
    /// Samples at the front of the backlog up to the last one rendered while a sound played.
    sound_samples: usize,
}

/// What a [`MicTap::pull`] handed out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pulled {
    /// Frames that came from the mic bus.
    pub frames: usize,
    /// Whether the real mic goes in with them.
    pub voice: bool,
}

impl MicTap {
    /// An empty tap.
    pub fn new() -> MicTap {
        MicTap::default()
    }

    /// Whether the real mic is left out while a sound plays (off: it always goes in).
    pub fn set_mute_voice(&self, on: bool) {
        self.lock().mute_voice = on;
    }

    /// Adds a buffer of the mic bus (stereo, interleaved) rendered at `rate`; `playing`:
    /// a sound played in it.
    pub(crate) fn push(&self, samples: &[f32], rate: u32, playing: bool) {
        let mut b = self.lock();
        if rate == MIC_RATE {
            b.samples.extend(samples);
        } else {
            b.resample(samples, f64::from(rate) / f64::from(MIC_RATE));
        }
        b.playing = playing;
        if playing {
            b.sound_samples = b.samples.len();
        }
        // Silence waits no longer than the buffer just pushed: with the output kept open
        // and the two clocks apart, it would pile up and hold the next sound back.
        let most = if b.sound_samples == 0 {
            samples.len() * MIC_RATE as usize / rate.max(1) as usize / CHANNELS * CHANNELS
        } else {
            BACKLOG_FRAMES * CHANNELS
        };
        let excess = b
            .samples
            .len()
            .saturating_sub(most.min(BACKLOG_FRAMES * CHANNELS));
        b.samples.drain(..excess);
        b.sound_samples = b.sound_samples.saturating_sub(excess);
    }

    /// The mixer is gone (the output closed): no sound plays any more.
    pub(crate) fn stopped(&self) {
        self.lock().playing = false;
    }

    /// Fills `out` (stereo, interleaved) with what waits, silence after it.
    pub fn pull(&self, out: &mut [f32]) -> Pulled {
        let mut b = self.lock();
        let voice = !(b.mute_voice && (b.playing || b.sound_samples > 0));
        let n = b.samples.len().min(out.len()) / CHANNELS * CHANNELS;
        for (o, s) in out.iter_mut().zip(b.samples.drain(..n)) {
            *o = s;
        }
        out[n..].fill(0.0);
        b.sound_samples = b.sound_samples.saturating_sub(n);
        Pulled {
            frames: n / CHANNELS,
            voice,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Backlog> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Backlog {
    /// Linear interpolation, `step` input frames per output frame.
    fn resample(&mut self, samples: &[f32], step: f64) {
        for frame in samples.as_chunks::<CHANNELS>().0 {
            while self.phase < 1.0 {
                let t = self.phase as f32;
                for (a, b) in self.last.iter().zip(frame) {
                    self.samples.push_back(a + (b - a) * t);
                }
                self.phase += step;
            }
            self.phase -= 1.0;
            self.last = *frame;
        }
    }
}
