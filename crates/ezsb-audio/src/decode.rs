//! Decoding with symphonia (MP3, WAV, FLAC, OGG Vorbis, AAC/M4A) into stereo f32 at the
//! output rate, resampled with rubato.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use symphonia::core::audio::GenericAudioBufferRef;
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use crate::mixer::CHANNELS;
use crate::resample::ChunkResampler;
#[doc(hidden)]
pub use crate::source::bytes_read_here;
use crate::source::{Budget, OggPages, Watched};

/// Frames per chunk a streaming sound sends to the mixer (before resampling).
const STREAM_CHUNK_FRAMES: usize = 4096;
/// Chunks a streaming decoder may run ahead of the mixer.
const STREAM_AHEAD: usize = 8;
/// AAC-LC encoders put this many silent frames before the audio.
const AAC_PRIMING_FRAMES: usize = 1024;

/// Sample rates a file may claim. Outside them the header is broken: resampling a WAV that
/// claims 1 Hz to 48 kHz once needed a ~390 MB buffer.
pub const SAMPLE_RATES: std::ops::RangeInclusive<u32> = 1_000..=768_000;

/// Most channels a file may claim; more is a broken header (decode buffers grow with it).
pub const MAX_CHANNELS: usize = 32;

/// Damaged packets in a row the decoder skips before it gives up on the file (a few
/// seconds of MP3), so a big file of garbage fails at once instead of being read whole.
pub const MAX_DAMAGED_PACKETS: usize = 100;

/// A file that can't be played, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    /// The file.
    pub path: PathBuf,
    /// What went wrong, for the user.
    pub reason: String,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "can't play {}: {}", self.path.display(), self.reason)
    }
}

impl std::error::Error for DecodeError {}

/// Checks that `path` can play: opens it and decodes its first audio. Cheap: one packet.
pub fn probe(path: &Path) -> Result<(), DecodeError> {
    Decoder::open(path)?.prime()
}

/// An open file, ready to decode.
pub struct Decoder {
    path: PathBuf,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    rate: u32,
    frames: Option<u64>,
    /// Frames still to drop from the start (encoder priming symphonia doesn't remove).
    skip: usize,
    /// Audio decoded ahead by [`Decoder::prime`], handed out first.
    first: Option<Vec<f32>>,
    /// Bytes the reader scanned since the last audio; reading fails when it runs out.
    budget: Budget,
}

impl Decoder {
    /// Opens `path` and reads its header. Fails for a file that is not audio symphonia knows.
    pub fn open(path: &Path) -> Result<Decoder, DecodeError> {
        let budget = Budget::default();
        let ogg = is_ogg(path);
        let watched = |budget: &Budget| {
            File::open(path)
                .map(|f| Watched::new(f, budget.clone(), ogg))
                .map_err(|e| DecodeError {
                    path: path.to_path_buf(),
                    reason: e.to_string(),
                })
        };
        let first = Self::open_source(path, Box::new(watched(&budget)?), budget.clone());
        if first.is_err() && !budget.is_spent() && ogg {
            // One damaged page among the first ones makes symphonia refuse an Ogg file:
            // try again without the damaged pages (not after a scan found no audio at all).
            let budget = Budget::default();
            let pages = OggPages::new(watched(&budget)?);
            if let Ok(decoder) = Self::open_source(path, Box::new(pages), budget) {
                return Ok(decoder);
            }
        }
        first
    }

    fn open_source(
        path: &Path,
        source: Box<dyn MediaSource>,
        budget: Budget,
    ) -> Result<Decoder, DecodeError> {
        let err = |reason: String| DecodeError {
            path: path.to_path_buf(),
            reason,
        };
        let mss = MediaSourceStream::new(source, Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let opened = guard(|| {
            let format = symphonia::default::get_probe().probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )?;
            let track = format
                .default_track(TrackType::Audio)
                .ok_or(SymError::Unsupported("no audio track"))?;
            let params = track
                .codec_params
                .as_ref()
                .and_then(|p| p.audio())
                .ok_or(SymError::Unsupported("no audio track"))?
                .clone();
            let track_id = track.id;
            let frames = track.num_frames;
            // symphonia's MP4 reader ignores the edit list, so AAC's encoder priming would
            // play as a short silence before the sound: skip it ourselves.
            let skip = match track.delay {
                None if params.codec == CODEC_ID_AAC => AAC_PRIMING_FRAMES,
                _ => 0,
            };
            // A broken header is refused before a decoder sizes its buffers by it.
            let channels = params.channels.as_ref().map(|c| c.count());
            let rate = match check_header(params.sample_rate, channels) {
                Ok(rate) => rate,
                Err(reason) => return Ok(Err(reason)),
            };
            let decoder = symphonia::default::get_codecs()
                .make_audio_decoder(&params, &AudioDecoderOptions::default())?;
            Ok(Ok((format, decoder, track_id, rate, frames, skip)))
        })
        .map_err(err)?;
        let (format, decoder, track_id, rate, frames, skip) = opened.map_err(err)?;
        Ok(Decoder {
            path: path.to_path_buf(),
            format,
            decoder,
            track_id,
            rate,
            frames,
            skip,
            first: None,
            budget,
        })
    }

    /// Decodes the first audio now, so a file that opens but holds no playable audio fails
    /// here rather than later. The audio is kept and plays first.
    pub fn prime(&mut self) -> Result<(), DecodeError> {
        if self.first.is_none() {
            match self.next_chunk()? {
                Some(chunk) => self.first = Some(chunk),
                None => return Err(self.error("no audio in the file".into())),
            }
        }
        Ok(())
    }

    /// The file's sample rate.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// The length in seconds, when the header tells.
    pub fn duration_seconds(&self) -> Option<f64> {
        self.frames.map(|f| f as f64 / f64::from(self.rate))
    }

    /// Decodes the whole file into stereo samples (interleaved) at `out_rate`.
    pub fn decode_all(mut self, out_rate: u32) -> Result<Vec<f32>, DecodeError> {
        let mut resampler = ChunkResampler::new(self.rate, out_rate);
        let mut out = Vec::new();
        let mut decoded = 0usize;
        while let Some(chunk) = self.next_chunk()? {
            decoded += chunk.len();
            out.extend(resampler.push(&chunk));
        }
        if decoded == 0 {
            return Err(self.error("no audio in the file".into()));
        }
        out.extend(resampler.finish());
        Ok(out)
    }

    /// Decodes on a thread of its own, sending stereo chunks at `out_rate` as the mixer
    /// takes them. The thread ends at the end of the file, at an error, or when the
    /// receiver is dropped (the sound was stopped).
    pub fn stream(mut self, out_rate: u32) -> Receiver<Vec<f32>> {
        let (tx, rx) = mpsc::sync_channel(STREAM_AHEAD);
        let spawned = std::thread::Builder::new()
            .name("ezsb-stream".into())
            .spawn(move || {
                let mut resampler = ChunkResampler::new(self.rate, out_rate);
                let mut pending = Vec::new();
                // An error mid-file ends the sound where it broke.
                while let Ok(Some(chunk)) = self.next_chunk() {
                    pending.extend(resampler.push(&chunk));
                    if pending.len() >= STREAM_CHUNK_FRAMES * CHANNELS
                        && tx.send(std::mem::take(&mut pending)).is_err()
                    {
                        return;
                    }
                }
                pending.extend(resampler.finish());
                let _ = tx.send(pending);
            });
        // Without a thread the receiver hangs up at once: the sound is silent, not a crash.
        drop(spawned);
        rx
    }

    /// The next packet's audio as stereo at the file's rate; `None` at the end.
    fn next_chunk(&mut self) -> Result<Option<Vec<f32>>, DecodeError> {
        if let Some(first) = self.first.take() {
            return Ok(Some(first));
        }
        let mut damaged = 0;
        loop {
            let format = &mut self.format;
            let decoder = &mut self.decoder;
            let track_id = self.track_id;
            let step = guard(|| {
                let packet = match format.next_packet() {
                    Ok(Some(p)) => p,
                    Ok(None) => return Ok(Step::End),
                    Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                        return Ok(Step::End)
                    }
                    Err(e) => return Err(e),
                };
                if packet.track_id != track_id {
                    return Ok(Step::Skip);
                }
                match decoder.decode(&packet) {
                    Ok(buf) => Ok(Step::Audio(to_stereo(&buf))),
                    // A damaged packet: skip it, as players do.
                    Err(SymError::DecodeError(_)) => Ok(Step::Damaged),
                    Err(e) => Err(e),
                }
            })
            .map_err(|reason| self.error(reason))?;
            match step {
                Step::Audio(mut samples) => {
                    self.budget.reset();
                    let drop = self.skip.min(samples.len() / CHANNELS);
                    self.skip -= drop;
                    samples.drain(..drop * CHANNELS);
                    if samples.is_empty() {
                        damaged = 0;
                        continue;
                    }
                    return Ok(Some(samples));
                }
                Step::Skip => continue,
                Step::Damaged => {
                    damaged += 1;
                    if damaged >= MAX_DAMAGED_PACKETS {
                        return Err(self.error(format!(
                            "{damaged} damaged packets in a row: the file is broken"
                        )));
                    }
                }
                Step::End => return Ok(None),
            }
        }
    }

    fn error(&self, reason: String) -> DecodeError {
        DecodeError {
            path: self.path.clone(),
            reason,
        }
    }
}

enum Step {
    Audio(Vec<f32>),
    /// A packet of another track.
    Skip,
    /// A packet that failed to decode.
    Damaged,
    End,
}

/// Whether the file starts like an Ogg file.
fn is_ogg(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && &magic == b"OggS"
}

/// The sample rate, if the header's rate and channel count are within reason.
fn check_header(rate: Option<u32>, channels: Option<usize>) -> Result<u32, String> {
    let rate = rate.ok_or("unknown sample rate")?;
    if !SAMPLE_RATES.contains(&rate) {
        return Err(format!("the file claims a sample rate of {rate} Hz"));
    }
    match channels {
        Some(0) => Err("the file claims no channels".into()),
        Some(n) if n > MAX_CHANNELS => Err(format!("the file claims {n} channels")),
        _ => Ok(rate),
    }
}

/// Runs symphonia code, turning its errors and any panic on malformed input into a reason.
fn guard<T>(f: impl FnOnce() -> Result<T, SymError>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the decoder failed on this file".into()),
    }
}

/// Interleaved stereo from any channel layout: mono is doubled, extra channels are dropped.
fn to_stereo(buf: &GenericAudioBufferRef<'_>) -> Vec<f32> {
    let channels = buf.spec().channels().count().max(1);
    let mut all = vec![0.0f32; buf.frames() * channels];
    buf.copy_to_slice_interleaved(&mut all);
    match channels {
        2 => all,
        1 => all.iter().flat_map(|&s| [s, s]).collect(),
        n => all.chunks_exact(n).flat_map(|f| [f[0], f[1]]).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_an_error_naming_it() {
        let e = Decoder::open(Path::new("/no/such/file.wav"))
            .err()
            .expect("error");
        assert_eq!(e.path, Path::new("/no/such/file.wav"));
        assert!(e.to_string().starts_with("can't play /no/such/file.wav: "));
    }

    #[test]
    fn a_header_with_absurd_channels_or_rate_is_refused() {
        assert_eq!(check_header(Some(48_000), Some(2)), Ok(48_000));
        assert_eq!(check_header(Some(48_000), None), Ok(48_000));
        assert_eq!(check_header(Some(48_000), Some(MAX_CHANNELS)), Ok(48_000));
        assert!(check_header(Some(48_000), Some(MAX_CHANNELS + 1)).is_err());
        assert!(check_header(Some(48_000), Some(0)).is_err());
        assert!(check_header(Some(1), Some(2)).is_err());
        assert!(check_header(None, Some(2)).is_err());
    }
}
