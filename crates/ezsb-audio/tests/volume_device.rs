//! Bus volumes, overlap and the output device, through the offline output.

use std::path::{Path, PathBuf};

use ezsb_audio::output::BUFFER_FRAMES;
use ezsb_audio::{Engine, Gains, OfflineHandle, OfflineOutput, PlayError};

const RATE: u32 = 48_000;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn offline_engine() -> (Engine, OfflineHandle) {
    let (output, handle) = OfflineOutput::new(RATE);
    (Engine::new(Box::new(output)), handle)
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, s| m.max(s.abs()))
}

fn gains(local: f32, mic: f32) -> Gains {
    Gains { local, mic }
}

#[test]
fn local_volume_zero_silences_only_the_local_bus_and_mic_zero_only_the_mic() {
    let (mut engine, out) = offline_engine();
    engine.set_gains(gains(0.0, 1.0));
    engine.play(&fixture("tone.wav")).unwrap();
    let first = out.render(BUFFER_FRAMES);
    assert_eq!(peak(&first.local), 0.0, "you hear nothing");
    assert!(peak(&first.mic) > 0.1, "the others still hear it");

    // Turned round while it plays: one buffer of ramp, then the other way round.
    engine.set_gains(gains(1.0, 0.0));
    out.render(BUFFER_FRAMES);
    let after = out.render(BUFFER_FRAMES);
    assert!(peak(&after.local) > 0.1);
    assert_eq!(peak(&after.mic), 0.0);
}

#[test]
fn a_volume_scales_its_bus_and_survives_the_output_reopening() {
    let tone = fixture("tone.wav");
    let (mut full, full_out) = offline_engine();
    full.play(&tone).unwrap();
    let reference = full_out.render(BUFFER_FRAMES).local;

    let (mut engine, out) = offline_engine();
    engine.set_gains(gains(0.5, 0.25));
    engine.play(&tone).unwrap();
    // Play to the end and let the output close when idle.
    for _ in 0..(RATE as usize / BUFFER_FRAMES + 2) {
        out.render(BUFFER_FRAMES);
        engine.update();
    }
    assert!(!out.is_open());

    engine.play(&tone).unwrap();
    assert_eq!(out.times_opened(), 2);
    let again = out.render(BUFFER_FRAMES);
    for ((l, m), r) in again.local.iter().zip(&again.mic).zip(&reference) {
        assert!((l - r * 0.5).abs() < 1e-6, "local {l} vs {r} at half");
        assert!((m - r * 0.25).abs() < 1e-6, "mic {m} vs {r} at a quarter");
    }
    assert_eq!(engine.gains(), gains(0.5, 0.25));
}

#[test]
fn a_sound_at_half_volume_plays_at_half_amplitude_on_both_buses() {
    let (tone, flac) = (fixture("tone.wav"), fixture("tone.flac"));
    let (mut full, full_out) = offline_engine();
    full.play(&tone).unwrap();
    let reference = full_out.render(BUFFER_FRAMES);
    assert!(peak(&reference.local) > 0.1, "the reference is not silent");

    let (mut engine, out) = offline_engine();
    engine.play_with_gain(&tone, 0.5).unwrap();
    let half = out.render(BUFFER_FRAMES);
    assert!(peak(&half.local) > 0.05, "half volume is not silence");
    for ((l, m), r) in half.local.iter().zip(&half.mic).zip(&reference.local) {
        assert!((l - r * 0.5).abs() < 1e-6, "local {l} vs {r} at half");
        assert!((m - r * 0.5).abs() < 1e-6, "mic {m} vs {r} at half");
    }

    // On top of the bus volumes, and only for that play: a second sound at full volume in
    // the same buffer is not scaled.
    let (mut alone, alone_out) = offline_engine();
    alone.play(&flac).unwrap();
    let flac_alone = alone_out.render(BUFFER_FRAMES).local;
    let (mut both, both_out) = offline_engine();
    both.set_gains(gains(0.5, 1.0));
    both.play_with_gain(&tone, 0.5).unwrap();
    both.play(&flac).unwrap();
    let mixed = both_out.render(BUFFER_FRAMES);
    for (((l, m), r), f) in mixed
        .local
        .iter()
        .zip(&mixed.mic)
        .zip(&reference.local)
        .zip(&flac_alone)
    {
        assert!((l - (r * 0.5 + f) * 0.5).abs() < 1e-5, "local {l}");
        assert!((m - (r * 0.5 + f)).abs() < 1e-5, "mic {m}");
    }
}

#[test]
fn with_overlap_off_a_new_sound_stops_the_one_playing() {
    let (tone, flac) = (fixture("tone.wav"), fixture("tone.flac"));
    let (mut engine, out) = offline_engine();
    assert!(engine.overlap(), "overlap is on by default");
    engine.set_overlap(false);
    engine.play(&tone).unwrap();
    out.render(BUFFER_FRAMES);
    engine.play(&flac).unwrap();
    assert!(!engine.is_playing(&tone));
    assert!(engine.is_playing(&flac));

    // What plays now is the flac alone.
    let (mut alone, alone_out) = offline_engine();
    alone.play(&flac).unwrap();
    assert_eq!(
        out.render(BUFFER_FRAMES).local,
        alone_out.render(BUFFER_FRAMES).local
    );

    // A sound that fails to decode leaves the playing one alone.
    assert!(engine.play(&fixture("corrupt.mp3")).is_err());
    assert!(engine.is_playing(&flac));
}

#[test]
fn with_overlap_on_sounds_play_together() {
    let (tone, flac) = (fixture("tone.wav"), fixture("tone.flac"));
    let (mut engine, _out) = offline_engine();
    engine.play(&tone).unwrap();
    engine.play(&flac).unwrap();
    assert!(engine.is_playing(&tone) && engine.is_playing(&flac));
}

#[test]
fn choosing_an_output_device_moves_playback_to_it() {
    let (output, out) = OfflineOutput::new(RATE);
    let output = output.with_devices(&["Speakers", "USB headset"]);
    let mut engine = Engine::new(Box::new(output));
    assert_eq!(engine.output_devices(), ["Speakers", "USB headset"]);
    assert_eq!(engine.output_device(), None);

    let tone = fixture("tone.wav");
    engine.play(&tone).unwrap();
    assert_eq!(out.opened_on(), None, "the system default first");

    engine.set_output_device(Some("USB headset".into()));
    assert!(!out.is_open(), "the old device closes");
    assert!(!engine.any_playing());
    engine.play(&tone).unwrap();
    assert_eq!(out.opened_on().as_deref(), Some("USB headset"));
    assert!(peak(&out.render(BUFFER_FRAMES).local) > 0.1);
    assert_eq!(engine.output_device(), Some("USB headset"));

    // Back to the default.
    engine.set_output_device(None);
    engine.play(&tone).unwrap();
    assert_eq!(out.opened_on(), None);
}

#[test]
fn a_device_that_is_gone_fails_with_a_message() {
    let (output, out) = OfflineOutput::new(RATE);
    let mut engine = Engine::new(Box::new(output.with_devices(&["Speakers"])));
    engine.set_output_device(Some("Unplugged".into()));
    match engine.play(&fixture("tone.wav")) {
        Err(PlayError::Output(e)) => assert!(e.to_string().contains("Unplugged"), "{e}"),
        other => panic!("expected an output error, got {other:?}"),
    }
    assert!(!out.is_open());
}

#[test]
fn a_broken_file_is_checked_before_the_chosen_device_opens() {
    let (output, out) = OfflineOutput::new(RATE);
    let mut engine = Engine::new(Box::new(output.with_devices(&["Speakers", "USB headset"])));
    for device in ["USB headset", "Unplugged"] {
        engine.set_output_device(Some(device.into()));
        match engine.play(&fixture("bad-rate.wav")) {
            Err(PlayError::Decode(_)) => {}
            other => panic!("expected a decode error on {device}, got {other:?}"),
        }
        assert!(!out.is_open(), "{device} stays shut for a broken file");
        assert!(!engine.is_output_open());
    }
}
