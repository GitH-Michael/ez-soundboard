//! The mic bus reaches the virtual mic through a [`MicTap`], at [`MIC_RATE`], whatever the
//! output's rate.

mod common;

use common::{fixture, offline_engine, peak};
use ezsb_audio::output::BUFFER_FRAMES;
use ezsb_audio::{Engine, MicTap, OfflineOutput, CHANNELS, MIC_RATE};

#[test]
fn the_tap_gets_what_the_mixer_renders_into_the_mic_bus() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.play(&fixture("tone.wav")).unwrap();
    let rendered = out.render(BUFFER_FRAMES);
    assert!(peak(&rendered.mic) > 0.1);

    let mut pulled = vec![1.0; BUFFER_FRAMES * CHANNELS];
    assert_eq!(tap.pull(&mut pulled).frames, BUFFER_FRAMES);
    assert_eq!(pulled, rendered.mic);

    // Nothing more rendered: the next pull is silence.
    assert_eq!(tap.pull(&mut pulled).frames, 0);
    assert_eq!(peak(&pulled), 0.0);
}

#[test]
fn an_output_at_another_rate_reaches_the_tap_at_the_mic_rate() {
    let (output, out) = OfflineOutput::new(MIC_RATE / 2);
    let mut engine = Engine::new(Box::new(output));
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.play(&fixture("tone.wav")).unwrap();
    out.render(BUFFER_FRAMES);

    let mut pulled = vec![0.0; 4 * BUFFER_FRAMES * CHANNELS];
    let frames = tap.pull(&mut pulled).frames;
    assert!(
        frames.abs_diff(2 * BUFFER_FRAMES) <= 1,
        "half the rate, twice the frames: {frames}"
    );
    assert!(peak(&pulled) > 0.1);
}

#[test]
fn a_tap_nobody_pulls_keeps_only_a_short_backlog() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.play(&fixture("tone.wav")).unwrap();
    out.render(MIC_RATE as usize); // a second of sound, never pulled

    let mut pulled = vec![0.0; MIC_RATE as usize * CHANNELS];
    let frames = tap.pull(&mut pulled).frames;
    assert!(
        frames <= MIC_RATE as usize / 4,
        "at most a quarter second waits: {frames} frames"
    );
}

#[test]
fn silence_never_piles_up_ahead_of_a_sound() {
    // Kept open, the output renders silence all the time; the virtual mic's clock runs a
    // little slower than it. A sound must not wait behind that silence (#17: 250 ms late).
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.set_keep_open(true);
    out.render(MIC_RATE as usize / 2); // half a second of silence, never pulled
    engine.play(&fixture("tone.wav")).unwrap();
    out.render(BUFFER_FRAMES);

    let mut pulled = vec![0.0; MIC_RATE as usize * CHANNELS];
    let frames = tap.pull(&mut pulled).frames;
    let first_sound = pulled.iter().position(|s| s.abs() > 0.01).unwrap() / CHANNELS;
    assert!(
        first_sound <= BUFFER_FRAMES,
        "the sound starts {first_sound} frames in ({frames} waited)"
    );
}

/// Renders `frames` and pulls what waits in `tap` (silence alone is cut to its last buffer):
/// whether the real mic goes in.
fn render_and_pull(out: &ezsb_audio::OfflineHandle, tap: &MicTap, frames: usize) -> bool {
    out.render(frames);
    let mut pulled = vec![0.0; frames * CHANNELS];
    let p = tap.pull(&mut pulled);
    assert!(
        p.frames > 0 && p.frames <= frames,
        "what was rendered is pulled"
    );
    p.voice
}

#[test]
fn with_mute_voice_on_the_real_mic_is_out_while_a_sound_plays_and_back_after() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.set_mute_voice(true);
    assert!(
        tap.pull(&mut [0.0; 2 * CHANNELS]).voice,
        "nothing plays yet"
    );

    engine.play(&fixture("tone.wav")).unwrap(); // half a second
    assert!(!render_and_pull(&out, &tap, BUFFER_FRAMES), "a sound plays");
    assert!(!render_and_pull(&out, &tap, MIC_RATE as usize / 8));
    // The tone ends within this stretch; the next buffers carry no sound.
    for _ in 0..4 {
        render_and_pull(&out, &tap, MIC_RATE as usize / 8);
    }
    assert!(
        render_and_pull(&out, &tap, BUFFER_FRAMES),
        "the last sound ended"
    );
}

#[test]
fn the_real_mic_stays_out_until_the_last_of_the_sound_is_pulled() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mute_voice(true);
    engine.set_mic_tap(tap.clone()); // the setting reaches a tap set after it
    engine.play(&fixture("tone.wav")).unwrap();
    out.render(BUFFER_FRAMES);
    engine.stop_all();
    out.render(BUFFER_FRAMES); // silence, after the sound's buffer
    let mut half = vec![0.0; BUFFER_FRAMES * CHANNELS];
    assert!(
        !tap.pull(&mut half).voice,
        "the sound is still in the backlog"
    );
    assert!(tap.pull(&mut half).voice, "only silence was left");
}

#[test]
fn an_output_that_closes_mid_sound_brings_the_real_mic_back() {
    let (output, out) = OfflineOutput::new(MIC_RATE);
    let mut engine = Engine::new(Box::new(output.with_devices(&["Headphones"])));
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.set_mute_voice(true);
    engine.play(&fixture("tone.wav")).unwrap();
    assert!(!render_and_pull(&out, &tap, BUFFER_FRAMES));
    engine.set_output_device(Some("Headphones".into())); // closes the output
    assert!(tap.pull(&mut [0.0; 2 * CHANNELS]).voice);
}

#[test]
fn with_mute_voice_off_the_real_mic_stays_in() {
    let (mut engine, out) = offline_engine();
    let tap = MicTap::new();
    engine.set_mic_tap(tap.clone());
    engine.play(&fixture("tone.wav")).unwrap();
    assert!(render_and_pull(&out, &tap, BUFFER_FRAMES));
    engine.set_mute_voice(true);
    engine.set_mute_voice(false);
    assert!(render_and_pull(&out, &tap, BUFFER_FRAMES));
}
