//! Stereo sample-rate conversion in chunks (rubato's FFT resampler), with the resampler's
//! delay trimmed so the output lines up with the input and has the expected length.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

use crate::mixer::CHANNELS;

const CHUNK_FRAMES: usize = 1024;

/// Runs a resampler to `rate` once on a thread of its own, from the other common rate
/// (44.1 kHz or 48 kHz), and drops what it made. The first resampler a process sets up is
/// slow (its code read from disk, the FFT set up): ~30 ms, which once made the first sound
/// at another rate than the output's miss the 50 ms click target (#54). Warmed here, that
/// play takes as long as any other.
pub(crate) fn warm(rate: u32) {
    let from = if rate == 44_100 { 48_000 } else { 44_100 };
    let spawned = std::thread::Builder::new()
        .name("ezsb-warm".into())
        .spawn(move || {
            let mut rs = ChunkResampler::new(from, rate);
            let silence = vec![0.0; 4 * CHUNK_FRAMES * CHANNELS];
            let _ = rs.push(&silence);
            let _ = rs.finish();
        });
    // Without a thread the first such play is a little slower, nothing more.
    drop(spawned);
}

/// Converts interleaved stereo from one rate to another, a chunk at a time.
pub(crate) struct ChunkResampler {
    inner: Option<Inner>,
}

struct Inner {
    rs: Fft<f32>,
    from: u64,
    to: u64,
    input: Vec<f32>,
    out_buf: Vec<f32>,
    delay_left: usize,
    in_frames: usize,
    out_frames: usize,
}

impl ChunkResampler {
    /// A converter from `from` to `to` frames per second (a plain copy when they match).
    pub fn new(from: u32, to: u32) -> ChunkResampler {
        let inner = (from != to)
            .then(|| {
                Fft::<f32>::new(
                    from as usize,
                    to as usize,
                    CHUNK_FRAMES,
                    CHANNELS,
                    FixedSync::Input,
                )
                .ok()
            })
            .flatten()
            .map(|rs| {
                let out_buf = vec![0.0; rs.output_frames_max() * CHANNELS];
                Inner {
                    delay_left: rs.output_delay(),
                    from: u64::from(from),
                    to: u64::from(to),
                    rs,
                    input: Vec::new(),
                    out_buf,
                    in_frames: 0,
                    out_frames: 0,
                }
            });
        ChunkResampler { inner }
    }

    /// Takes `chunk` (interleaved stereo) and returns what is ready of the output.
    pub fn push(&mut self, chunk: &[f32]) -> Vec<f32> {
        let Some(inner) = &mut self.inner else {
            return chunk.to_vec();
        };
        inner.input.extend_from_slice(chunk);
        inner.in_frames += chunk.len() / CHANNELS;
        let mut out = Vec::new();
        while inner.input.len() / CHANNELS >= inner.rs.input_frames_next() {
            let n = inner.rs.input_frames_next();
            let used = inner.process(n, None, &mut out);
            inner.input.drain(..used * CHANNELS);
        }
        out
    }

    /// Flushes the rest: the output then holds the input's length times the rate ratio.
    pub fn finish(&mut self) -> Vec<f32> {
        let Some(inner) = &mut self.inner else {
            return Vec::new();
        };
        let expected = (inner.in_frames as u64 * inner.to).div_ceil(inner.from) as usize;
        let mut out = Vec::new();
        // The delay plus one chunk is all that is left; the bound only guards a bad resampler.
        let rounds = inner.delay_left / CHUNK_FRAMES.max(1) + 4;
        for _ in 0..rounds {
            if inner.out_frames >= expected {
                break;
            }
            let n = inner.rs.input_frames_next();
            let have = (inner.input.len() / CHANNELS).min(n);
            inner.input.resize(n * CHANNELS, 0.0);
            inner.process(n, Some(have), &mut out);
            inner.input.clear();
        }
        let extra = inner.out_frames.saturating_sub(expected);
        out.truncate(out.len().saturating_sub(extra * CHANNELS));
        inner.out_frames -= extra;
        out
    }
}

impl Inner {
    /// Resamples the first `n` input frames (`partial` of them real) into `out`; returns the
    /// frames used.
    fn process(&mut self, n: usize, partial: Option<usize>, out: &mut Vec<f32>) -> usize {
        let input = InterleavedSlice::new(&self.input[..n * CHANNELS], CHANNELS, n)
            .expect("input sized to the resampler");
        let max = self.out_buf.len() / CHANNELS;
        let mut output = InterleavedSlice::new_mut(&mut self.out_buf, CHANNELS, max)
            .expect("output sized to the resampler");
        let indexing = partial.map(|p| Indexing {
            partial_len: Some(p),
            ..Indexing::new()
        });
        let Ok((used, made)) = self
            .rs
            .process_into_buffer(&input, &mut output, indexing.as_ref())
        else {
            return n;
        };
        let skip = self.delay_left.min(made);
        self.delay_left -= skip;
        out.extend_from_slice(&self.out_buf[skip * CHANNELS..made * CHANNELS]);
        self.out_frames += made - skip;
        used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, frames: usize, hz: f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 0.5;
                [s, s]
            })
            .collect()
    }

    fn run(from: u32, to: u32, input: &[f32], chunk: usize) -> Vec<f32> {
        let mut r = ChunkResampler::new(from, to);
        let mut out = Vec::new();
        for c in input.chunks(chunk * CHANNELS) {
            out.extend(r.push(c));
        }
        out.extend(r.finish());
        out
    }

    #[test]
    fn same_rate_is_a_copy() {
        let input = tone(48_000, 1000, 440.0);
        assert_eq!(run(48_000, 48_000, &input, 300), input);
    }

    #[test]
    fn output_has_the_expected_length_and_lines_up() {
        let input = tone(44_100, 22_050, 441.0);
        let out = run(44_100, 48_000, &input, 777);
        assert_eq!(out.len() / CHANNELS, 24_000);
        // The 441 Hz tone at 48 kHz: compare the middle with a fresh sine (delay trimmed).
        let reference = tone(48_000, 24_000, 441.0);
        for i in (2_000..22_000).step_by(97) {
            let d = (out[i * 2] - reference[i * 2]).abs();
            assert!(
                d < 0.01,
                "frame {i}: {} vs {}",
                out[i * 2],
                reference[i * 2]
            );
        }
    }
}
