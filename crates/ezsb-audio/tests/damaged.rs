//! Damaged files fail fast and before the output opens: a big file of damaged packets is
//! given up on early, and a file that broke after it was cached is checked again when the
//! output's rate changes (and the output closes again if it then can't be played).

mod common;

use std::path::Path;

use common::{fixture, offline_engine, peak, temp_dir, RATE};
use ezsb_audio::decode::{probe, MAX_DAMAGED_PACKETS};
use ezsb_audio::output::{Running, BUFFER_FRAMES};
use ezsb_audio::{Engine, Mixer, OfflineHandle, OfflineOutput, Output, OutputError, PlayError};

/// Writes `frames` MPEG-1 Layer 3 frames (32 kb/s, 48 kHz, mono: the smallest frames) with valid headers
/// whose side info is damaged (`big_values` over 288), so every packet fails to decode.
fn write_damaged_mp3(path: &Path, frames: usize) {
    const FRAME: usize = 96; // 144 * 32_000 / 48_000, no padding
    let mut frame = vec![0u8; FRAME];
    frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x14, 0xC0]);
    // Side info from byte 4: main_data_begin, private bits, scfsi and part2_3_length are 0
    // (30 bits), then big_values is 511.
    frame[4 + 3] = 0x03;
    frame[4 + 4] = 0xFE;
    let mut bytes = Vec::with_capacity(FRAME * frames);
    for _ in 0..frames {
        bytes.extend_from_slice(&frame);
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn a_big_file_of_damaged_packets_fails_quickly() {
    let dir = temp_dir("damaged-packets");
    let path = dir.join("damaged.mp3");
    // 500,000 packets (~48 MB). "Quickly" is counted in packets, not timed (a loaded machine
    // misses a tight wall-clock bound): the decoder gives up after MAX_DAMAGED_PACKETS packets
    // in a row; without that cap it would read the whole file and end with "no audio".
    write_damaged_mp3(&path, 500_000);
    let gave_up = format!("{MAX_DAMAGED_PACKETS} damaged packets in a row");

    let e = probe(&path).expect_err("probe");
    assert_eq!(e.path, path);
    assert!(e.reason.contains(&gave_up), "probe: {}", e.reason);

    let (mut engine, out) = offline_engine();
    match engine.play(&path) {
        Err(PlayError::Decode(e)) => {
            assert_eq!(e.path, path);
            assert!(e.reason.contains(&gave_up), "play: {}", e.reason);
        }
        other => panic!("expected a decode error, got {other:?}"),
    }
    assert_eq!(out.times_opened(), 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Offline outputs by device name, each at its own rate: changing device changes the rate.
struct ByDevice {
    outputs: Vec<(Option<String>, OfflineOutput)>,
    device: Option<String>,
}

impl Output for ByDevice {
    fn open(&mut self, mixer: Mixer) -> Result<Box<dyn Running>, OutputError> {
        let (_, output) = self
            .outputs
            .iter_mut()
            .find(|(name, _)| *name == self.device)
            .ok_or_else(|| OutputError::new("no such device"))?;
        output.open(mixer)
    }

    fn devices(&self) -> Vec<String> {
        self.outputs.iter().filter_map(|(n, _)| n.clone()).collect()
    }

    fn set_device(&mut self, name: Option<String>) {
        self.device = name;
    }
}

/// An engine whose default device runs at 48 kHz and whose device "other" at 44.1 kHz.
fn two_rate_engine() -> (Engine, OfflineHandle, OfflineHandle) {
    let (a, default) = OfflineOutput::new(48_000);
    let (b, other) = OfflineOutput::new(44_100);
    let output = ByDevice {
        outputs: vec![(None, a), (Some("other".into()), b)],
        device: None,
    };
    (Engine::new(Box::new(output)), default, other)
}

#[test]
fn a_file_broken_since_it_was_cached_at_another_rate_never_opens_the_output() {
    let dir = temp_dir("rate-miss");
    let path = dir.join("beep.wav");
    std::fs::copy(fixture("tone.wav"), &path).unwrap();
    let (mut engine, default, other) = two_rate_engine();
    engine.play(&path).unwrap();
    default.render(BUFFER_FRAMES);
    engine.stop_all();

    // The clip is cached at 48 kHz only; the new device runs at 44.1 kHz.
    engine.set_output_device(Some("other".into()));
    std::fs::write(&path, b"This file broke after it played.").unwrap();
    match engine.play(&path) {
        Err(PlayError::Decode(e)) => assert_eq!(e.path, path),
        other => panic!("expected a decode error, got {other:?}"),
    }
    assert_eq!(other.times_opened(), 0, "a broken file opened the output");
    assert!(!engine.is_output_open());

    // Fixed again, it plays on the new device.
    std::fs::copy(fixture("tone.wav"), &path).unwrap();
    engine.play(&path).unwrap();
    assert_eq!(other.times_opened(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Opens its outputs in turn: the device comes back at another rate each time it opens.
struct Alternating {
    outputs: Vec<OfflineOutput>,
    next: usize,
}

impl Output for Alternating {
    fn open(&mut self, mixer: Mixer) -> Result<Box<dyn Running>, OutputError> {
        let i = self.next % self.outputs.len();
        self.next += 1;
        self.outputs[i].open(mixer)
    }

    fn devices(&self) -> Vec<String> {
        Vec::new()
    }

    fn set_device(&mut self, _name: Option<String>) {}
}

/// An engine whose output opens at 48 kHz first and at 44.1 kHz the next time.
fn alternating_engine() -> (Engine, OfflineHandle, OfflineHandle) {
    let (a, first) = OfflineOutput::new(RATE);
    let (b, second) = OfflineOutput::new(44_100);
    let output = Alternating {
        outputs: vec![a, b],
        next: 0,
    };
    (Engine::new(Box::new(output)), first, second)
}

/// Plays `path` (a clip of a second at most) to its end and lets the idle output close.
fn play_until_closed(engine: &mut Engine, out: &OfflineHandle, path: &Path) {
    engine.play(path).unwrap();
    for _ in 0..(RATE as usize / BUFFER_FRAMES + 2) {
        out.render(BUFFER_FRAMES);
        engine.update();
    }
    assert!(!engine.is_output_open(), "the idle output should close");
}

#[test]
fn a_device_back_at_another_rate_with_a_broken_file_closes_the_output_again() {
    let dir = temp_dir("rate-back-broken");
    let path = dir.join("beep.wav");
    std::fs::copy(fixture("tone.wav"), &path).unwrap();
    let (mut engine, first, second) = alternating_engine();
    play_until_closed(&mut engine, &first, &path);

    // Cached at 48 kHz, the device comes back at 44.1 kHz: the file is only read then.
    std::fs::write(&path, b"broken since it played").unwrap();
    match engine.play(&path) {
        Err(PlayError::Decode(e)) => assert_eq!(e.path, path),
        other => panic!("expected a decode error, got {other:?}"),
    }
    assert_eq!(second.times_opened(), 1);
    assert!(
        !second.is_open(),
        "the output stayed open after the decode error"
    );
    assert!(!engine.is_output_open());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_device_back_at_another_rate_with_a_file_of_no_audio_is_a_decode_error() {
    let dir = temp_dir("rate-back-no-audio");
    let path = dir.join("beep.mp3");
    std::fs::copy(fixture("tone.mp3"), &path).unwrap();
    let (mut engine, first, second) = alternating_engine();
    play_until_closed(&mut engine, &first, &path);

    // It still opens, but none of its packets decode: too long to cache, it would stream silence.
    write_damaged_mp3(&path, 1_000);
    match engine.play(&path) {
        Err(PlayError::Decode(e)) => assert_eq!(e.path, path),
        other => panic!("expected a decode error, got {other:?}"),
    }
    assert!(!second.is_open());
    assert!(!engine.is_output_open());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_cached_clip_plays_from_the_cache_when_the_output_comes_back_at_its_rate() {
    let dir = temp_dir("rate-back-same");
    let path = dir.join("beep.wav");
    std::fs::copy(fixture("tone.wav"), &path).unwrap();
    let (mut engine, out) = offline_engine();
    play_until_closed(&mut engine, &out, &path);

    // The output last ran at the clip's rate, so the file isn't read again: it plays as cached.
    std::fs::write(&path, b"broken since it played").unwrap();
    engine.play(&path).unwrap();
    assert_eq!(out.times_opened(), 2);
    assert!(peak(&out.render(BUFFER_FRAMES).local) > 0.0);
    std::fs::remove_dir_all(&dir).unwrap();
}
