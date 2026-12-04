//! The engine end to end, through the offline output: decode, mix, stop, unplayable files.

mod common;

use std::path::Path;
use std::time::Duration;

use common::{fixture, offline_engine, peak, sine, temp_dir, write_wav, RATE};
use ezsb_audio::decode::{probe, Decoder};
use ezsb_audio::output::BUFFER_FRAMES;
use ezsb_audio::{DeviceOutput, Engine, PlayError, CHANNELS};

#[test]
fn each_format_decodes_to_the_expected_length() {
    // The fixtures are 0.5 s at 44.1 kHz (peak 1/8): 24 000 frames at 48 kHz.
    for name in ["tone.wav", "tone.flac", "tone.mp3", "tone.ogg", "tone.m4a"] {
        let samples = Decoder::open(&fixture(name))
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .decode_all(RATE)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let frames = samples.len() / CHANNELS;
        assert!(
            frames.abs_diff(24_000) <= BUFFER_FRAMES,
            "{name}: {frames} frames, expected 24000 within {BUFFER_FRAMES}"
        );
        assert!(peak(&samples) > 0.1, "{name}: no tone in it");
        let start = samples.iter().position(|s| s.abs() > 0.01).unwrap() / CHANNELS;
        assert!(
            start < 100,
            "{name}: {start} frames of silence before the tone"
        );
    }
}

#[test]
fn two_overlapping_tones_render_to_the_reference() {
    let dir = temp_dir("two-tones");
    let a = sine(RATE, 4_800, 440.0, 0.4);
    let b = sine(RATE, 4_800, 660.0, 0.3);
    write_wav(&dir.join("a.wav"), RATE, 2, &a);
    write_wav(&dir.join("b.wav"), RATE, 2, &b);
    let (mut engine, out) = offline_engine();

    engine.play(&dir.join("a.wav")).unwrap();
    let mut local = out.render(2_000).local;
    engine.play(&dir.join("b.wav")).unwrap();
    local.extend(out.render(8_000).local);

    // b starts 2 000 frames after a.
    let mut reference = vec![0.0f32; 10_000 * CHANNELS];
    for (i, s) in a.iter().enumerate() {
        reference[i] += f32::from(*s) / 32768.0;
    }
    for (i, s) in b.iter().enumerate() {
        reference[2_000 * CHANNELS + i] += f32::from(*s) / 32768.0;
    }
    for (i, (got, want)) in local.iter().zip(&reference).enumerate() {
        assert!((got - want).abs() < 1e-6, "sample {i}: {got} vs {want}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn stop_and_stop_all_silence_the_local_bus_within_one_buffer() {
    let (mut engine, out) = offline_engine();
    let tone = fixture("tone.wav");
    let flac = fixture("tone.flac");

    engine.play(&tone).unwrap();
    engine.play(&flac).unwrap();
    assert!(peak(&out.render(BUFFER_FRAMES).local) > 0.1);
    engine.stop(&tone);
    assert!(!engine.is_playing(&tone));
    assert!(engine.is_playing(&flac));
    let after_stop = out.render(BUFFER_FRAMES).local;
    assert!(peak(&after_stop) > 0.05, "the other sound plays on");

    // The flac's tone alone: the same as rendering it by itself.
    let (mut alone, alone_out) = offline_engine();
    alone.play(&flac).unwrap();
    alone_out.render(BUFFER_FRAMES);
    assert_eq!(after_stop, alone_out.render(BUFFER_FRAMES).local);

    engine.play(&tone).unwrap();
    engine.stop_all();
    assert!(!engine.any_playing());
    assert_eq!(peak(&out.render(BUFFER_FRAMES).local), 0.0);
}

#[test]
fn a_corrupt_file_is_unplayable_and_the_others_still_play() {
    let (mut engine, out) = offline_engine();
    match engine.play(&fixture("corrupt.mp3")) {
        Err(PlayError::Decode(e)) => assert_eq!(e.path, fixture("corrupt.mp3")),
        other => panic!("expected a decode error, got {other:?}"),
    }
    engine.play(&fixture("tone.ogg")).unwrap();
    assert!(peak(&out.render(BUFFER_FRAMES).local) > 0.1);
}

#[test]
fn a_long_file_streams_to_its_full_length() {
    let dir = temp_dir("long");
    let path = dir.join("long.wav");
    // 12 s at 8 kHz: longer than the cache limit, so it streams.
    write_wav(&path, 8_000, 2, &sine(8_000, 96_000, 200.0, 0.5));
    let (mut engine, out) = offline_engine();
    engine.play(&path).unwrap();

    let mut frames_with_sound = 0;
    for _ in 0..(13 * RATE as usize / BUFFER_FRAMES) {
        let local = out.render(BUFFER_FRAMES).local;
        if peak(&local) > 0.0 {
            frames_with_sound += BUFFER_FRAMES;
        }
        engine.update();
    }
    let expected = 12 * RATE as usize;
    assert!(
        frames_with_sound.abs_diff(expected) <= BUFFER_FRAMES,
        "{frames_with_sound} frames with sound, expected {expected}"
    );
    assert!(!engine.any_playing());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_output_opens_on_first_play_and_closes_when_idle() {
    let (mut engine, out) = offline_engine();
    assert!(!out.is_open());
    engine.play(&fixture("tone.wav")).unwrap();
    assert!(out.is_open());
    // 0.5 s of tone, then 0.5 s of silence before the mixer reports idle.
    for _ in 0..(RATE as usize / BUFFER_FRAMES + 2) {
        out.render(BUFFER_FRAMES);
        engine.update();
    }
    assert!(!engine.any_playing());
    assert!(!out.is_open());
    assert!(!engine.is_output_open());

    // A second play opens it again and still sounds (now from the cache).
    engine.play(&fixture("tone.wav")).unwrap();
    assert!(peak(&out.render(BUFFER_FRAMES).local) > 0.1);
    assert_eq!(out.times_opened(), 2);
}

#[test]
fn kept_open_the_output_opens_at_once_and_stays_open_when_idle() {
    let (mut engine, out) = offline_engine();
    engine.set_keep_open(true);
    assert!(out.is_open());
    engine.play(&fixture("tone.wav")).unwrap();
    for _ in 0..(RATE as usize / BUFFER_FRAMES + 2) {
        out.render(BUFFER_FRAMES);
        engine.update();
    }
    assert!(!engine.any_playing());
    assert!(out.is_open());
    // The next play uses the open output, without opening it again.
    engine.play(&fixture("tone.wav")).unwrap();
    assert!(peak(&out.render(BUFFER_FRAMES).local) > 0.1);
    assert_eq!(out.times_opened(), 1);

    // Let go, the idle output closes as before.
    engine.set_keep_open(false);
    for _ in 0..(RATE as usize / BUFFER_FRAMES + 2) {
        out.render(BUFFER_FRAMES);
        engine.update();
    }
    assert!(!out.is_open());
}

#[test]
fn without_an_audio_device_play_fails_with_a_message() {
    let mut engine = Engine::new(Box::new(DeviceOutput::new()));
    let result = engine.play(&fixture("tone.wav"));
    if Path::new("/dev/snd").exists() {
        return; // a machine with sound: opening may work, it must just not panic
    }
    match result {
        Err(PlayError::Output(e)) => assert!(!e.to_string().is_empty()),
        other => panic!("expected an output error, got {other:?}"),
    }
    assert!(!engine.is_output_open());
}

#[test]
fn a_corrupt_file_never_opens_the_output() {
    let (mut engine, out) = offline_engine();
    assert!(matches!(
        engine.play(&fixture("corrupt.mp3")),
        Err(PlayError::Decode(_))
    ));
    assert_eq!(out.times_opened(), 0);
    assert!(!engine.is_output_open());
}

#[test]
fn a_corrupt_file_is_a_decode_error_even_without_an_audio_device() {
    // The file is checked before the device is opened, so this holds with or without sound.
    let mut engine = Engine::new(Box::new(DeviceOutput::new()));
    match engine.play(&fixture("corrupt.mp3")) {
        Err(PlayError::Decode(e)) => assert_eq!(e.path, fixture("corrupt.mp3")),
        other => panic!("expected a decode error, got {other:?}"),
    }
    assert!(!engine.is_output_open());
}

#[test]
fn probing_tells_playable_files_from_broken_ones() {
    for name in ["tone.wav", "tone.flac", "tone.mp3", "tone.ogg", "tone.m4a"] {
        if let Err(e) = probe(&fixture(name)) {
            panic!("{name}: {e}");
        }
    }
    for name in ["corrupt.mp3", "bad-rate.wav", "bad-channels.wav"] {
        let e = probe(&fixture(name)).expect_err(name);
        assert_eq!(e.path, fixture(name));
    }
    // The edges of the accepted sample rates.
    let dir = temp_dir("rate-edges");
    for (rate, ok) in [
        (999, false),
        (1_000, true),
        (768_000, true),
        (768_001, false),
    ] {
        let path = dir.join(format!("{rate}.wav"));
        write_wav(&path, rate, 2, &sine(rate, 2_000, 100.0, 0.5));
        assert_eq!(probe(&path).is_ok(), ok, "{rate} Hz");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_short_clip_plays_again_from_memory_without_reading_the_file() {
    let dir = temp_dir("cached");
    let path = dir.join("beep.wav");
    std::fs::copy(fixture("tone.wav"), &path).unwrap();
    let (mut engine, out) = offline_engine();
    engine.play(&path).unwrap();
    let first = out.render(BUFFER_FRAMES).local;
    engine.stop_all();

    // Gone from disk: a second play can only come from the cache, not a second decode.
    std::fs::remove_file(&path).unwrap();
    engine.play(&path).unwrap();
    assert_eq!(out.render(BUFFER_FRAMES).local, first);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_long_file_is_not_kept_in_memory() {
    let dir = temp_dir("not-cached");
    let path = dir.join("long.wav");
    // 11 s: over the cache limit.
    write_wav(&path, 8_000, 2, &sine(8_000, 88_000, 200.0, 0.5));
    let (mut engine, out) = offline_engine();
    engine.play(&path).unwrap();
    assert!(peak(&out.render(BUFFER_FRAMES).local) > 0.1);
    engine.stop_all();
    std::fs::remove_file(&path).unwrap();

    // On Windows a removed file keeps its name (and opens) until the stopped sound's
    // decoder thread has closed it: give that thread a moment.
    let start = std::time::Instant::now();
    let mut played = engine.play(&path);
    while played.is_ok() && start.elapsed() < Duration::from_secs(5) {
        engine.stop_all();
        out.render(BUFFER_FRAMES);
        std::thread::sleep(Duration::from_millis(20));
        played = engine.play(&path);
    }
    assert!(matches!(played, Err(PlayError::Decode(_))));
    std::fs::remove_dir_all(&dir).unwrap();
}
