//! The virtual mic's buffer: the mic bus with the real mic added, faded out while a
//! sound plays (with "mute my mic while a sound plays" on).

use crate::mic_tap::MIC_RATE;
use crate::mixer::CHANNELS;

/// Frames the real mic takes to fade out or back in (10 ms), so muting it doesn't click.
const VOICE_RAMP_FRAMES: f32 = MIC_RATE as f32 / 100.0;

/// The source's buffer and how loud the real mic goes into it.
pub(crate) struct Mix {
    pub(crate) buffer: Vec<f32>,
    /// The real mic's gain at the end of the last buffer: 1.0 in, 0.0 muted.
    voice_gain: f32,
}

impl Default for Mix {
    fn default() -> Mix {
        Mix {
            buffer: Vec::new(),
            voice_gain: 1.0,
        }
    }
}

impl Mix {
    /// Adds the real mic's samples (stereo, interleaved) to the front of the buffer, fading
    /// it out (`voice` false) or back in. The caller drains them either way, so the voice
    /// that comes back is the live one.
    pub(crate) fn add_voice(&mut self, real: impl Iterator<Item = f32>, voice: bool) {
        let target = if voice { 1.0 } else { 0.0 };
        let step = 1.0 / VOICE_RAMP_FRAMES;
        let mut real = real.peekable();
        for frame in self.buffer.as_chunks_mut::<CHANNELS>().0 {
            if real.peek().is_none() {
                break;
            }
            self.voice_gain = if self.voice_gain < target {
                (self.voice_gain + step).min(target)
            } else {
                (self.voice_gain - step).max(target)
            };
            for (m, r) in frame.iter_mut().zip(real.by_ref()) {
                *m += r * self.voice_gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Mix, VOICE_RAMP_FRAMES};
    use crate::mixer::CHANNELS;

    /// A buffer of `frames` silent frames with the real mic at `gain`, after adding a
    /// steady real mic of 0.5 with `voice`.
    fn mixed(frames: usize, gain: f32, voice: bool) -> Mix {
        let mut mix = Mix {
            buffer: vec![0.0; frames * CHANNELS],
            voice_gain: gain,
        };
        mix.add_voice(std::iter::repeat_n(0.5, frames * CHANNELS), voice);
        mix
    }

    #[test]
    fn the_real_mic_goes_in_whole_while_it_is_not_muted() {
        let mix = mixed(64, 1.0, true);
        assert!(mix.buffer.iter().all(|&s| s == 0.5));
    }

    #[test]
    fn a_muted_real_mic_fades_out_within_ten_ms_and_stays_out() {
        let ramp = VOICE_RAMP_FRAMES as usize;
        let mix = mixed(2 * ramp, 1.0, false);
        let (fade, after) = mix.buffer.split_at(ramp * CHANNELS);
        assert!(
            fade[0] > 0.49 && fade[0] < 0.5,
            "it starts near full: {}",
            fade[0]
        );
        assert!(fade.windows(2).all(|w| w[1] <= w[0]), "it only falls");
        assert!(after.iter().all(|&s| s == 0.0), "then it is silent");
        assert_eq!(mix.voice_gain, 0.0);

        let back = mixed(2 * ramp, 0.0, true);
        assert!(back.buffer[0] < 0.01, "it comes back from silence");
        assert!(back.buffer[ramp * CHANNELS..].iter().all(|&s| s == 0.5));
    }

    #[test]
    fn a_short_real_mic_backlog_fills_only_the_front() {
        let mut mix = Mix {
            buffer: vec![0.0; 8 * CHANNELS],
            voice_gain: 1.0,
        };
        mix.add_voice(std::iter::repeat_n(0.5, 2 * CHANNELS), true);
        assert_eq!(&mix.buffer[..2 * CHANNELS], &[0.5; 2 * CHANNELS]);
        assert!(mix.buffer[2 * CHANNELS..].iter().all(|&s| s == 0.0));
    }
}
