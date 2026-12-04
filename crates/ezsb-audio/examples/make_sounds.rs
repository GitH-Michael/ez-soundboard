//! Writes a folder of generated sounds for scripts/measure.sh (the container has no ffmpeg).
//!
//!   cargo run --release -p ezsb-audio --example make_sounds -- <folder> [count] [long]
//!
//! `count` (default 200) 16-bit WAV tones named `sound-001.wav`…: the last `long` (default 4)
//! are 30 s, 44.1 kHz stereo (longer than the clip cache takes, so they stream and resample);
//! the others last 1 to 4 s, at 48 or 44.1 kHz, mono or stereo. Each starts loud on its
//! first sample, so a recording shows the exact moment it began.

use std::io::{self, Write};
use std::path::Path;

/// How one generated sound is made.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    rate: u32,
    channels: u16,
    seconds: f32,
    hz: f32,
}

/// The shape of sound `i` (0-based) of `count`, the last `long` of them long.
fn shape(i: usize, count: usize, long: usize) -> Shape {
    let hz = 220.0 + 10.0 * (i % 60) as f32;
    if i + long >= count {
        return Shape {
            rate: 44_100,
            channels: 2,
            seconds: 30.0,
            hz,
        };
    }
    Shape {
        rate: if i.is_multiple_of(2) { 48_000 } else { 44_100 },
        channels: if i.is_multiple_of(3) { 2 } else { 1 },
        seconds: 1.0 + (i % 4) as f32,
        hz,
    }
}

/// A 16-bit PCM WAV of a cosine tone at a third of full scale.
fn wav(s: Shape) -> Vec<u8> {
    let frames = (s.seconds * s.rate as f32) as u32;
    let data_len = frames * u32::from(s.channels) * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&s.channels.to_le_bytes());
    out.extend_from_slice(&s.rate.to_le_bytes());
    out.extend_from_slice(&(s.rate * u32::from(s.channels) * 2).to_le_bytes());
    out.extend_from_slice(&(s.channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    let step = std::f32::consts::TAU * s.hz / s.rate as f32;
    for n in 0..frames {
        let v = ((n as f32 * step).cos() * f32::from(i16::MAX) / 3.0) as i16;
        for _ in 0..s.channels {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

fn write_all(dir: &Path, count: usize, long: usize) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for i in 0..count {
        let name = format!("sound-{:03}.wav", i + 1);
        let mut file = std::fs::File::create(dir.join(name))?;
        file.write_all(&wav(shape(i, count, long)))?;
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dir) = args.first() else {
        eprintln!("usage: make_sounds <folder> [count] [long]");
        std::process::exit(2);
    };
    let count = args
        .get(1)
        .map_or(200, |a| a.parse().expect("count is a number"));
    let long = args
        .get(2)
        .map_or(4, |a| a.parse().expect("long is a number"));
    if let Err(e) = write_all(Path::new(dir), count, long) {
        eprintln!("make_sounds: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_ones_are_long_and_the_rest_vary() {
        let shapes: Vec<Shape> = (0..10).map(|i| shape(i, 10, 4)).collect();
        assert!(shapes[6..]
            .iter()
            .all(|s| s.seconds == 30.0 && s.channels == 2));
        assert!(shapes[..6].iter().all(|s| s.seconds <= 4.0));
        assert!(shapes[..6].iter().any(|s| s.rate == 44_100));
        assert!(shapes[..6].iter().any(|s| s.channels == 1));
    }

    #[test]
    fn a_wav_decodes_and_starts_loud() {
        let s = Shape {
            rate: 48_000,
            channels: 2,
            seconds: 0.5,
            hz: 440.0,
        };
        let dir = std::env::temp_dir().join(format!("ezsb-make-sounds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.wav");
        std::fs::write(&path, wav(s)).unwrap();
        let mut d = ezsb_audio::decode::Decoder::open(&path).unwrap();
        d.prime().unwrap();
        let samples = d.decode_all(48_000).unwrap();
        assert_eq!(samples.len(), 24_000 * 2);
        assert!(samples[0] > 0.3, "first sample {}", samples[0]);
        std::fs::remove_file(&path).unwrap();
    }
}
