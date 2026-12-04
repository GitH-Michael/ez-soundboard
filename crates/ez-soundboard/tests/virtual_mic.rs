//! The virtual mic in a real PipeWire graph: the binary under Xvfb with `--output null`, a
//! headless PipeWire + WirePlumber and a stand-in real mic, all from
//! `scripts/pipewire-session.sh` (AGENTS.md "Run and test"); one test builds the app's audio
//! side in its own process instead, to switch the output device. Without that session
//! (`EZSB_PIPEWIRE` unset) the tests do nothing.
//!
//! There is one graph and one "ez-soundboard-mic" node name, so the tests take turns.
//!
//! Each test's timeline runs on the recording, not the wall clock: on a busy machine the
//! recorder links seconds after it was started and the graph's clock falls behind, so "1.5 s
//! of voice" is 1.5 s recorded, counted from where the real mic is first heard.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};

use common::pipewire::{in_session, pipewire_dir, pw, strength, wav_samples, Killed};
use common::{wait_until, write_tone, Xvfb};
use ezsb_audio::virtual_mic::{DefaultMic, VirtualMic};
use ezsb_audio::{Engine, MicTap, NullOutput};

const BIN: &str = env!("CARGO_BIN_EXE_ez-soundboard");
/// What the app plays over its socket.
const SOUND_HZ: f32 = 440.0;
/// What the stand-in real mic plays, quieter than the sound so the sound is the peak.
const VOICE_HZ: f32 = 1000.0;
/// The stand-in real mic's volume.
const VOICE_VOLUME: f32 = 0.3;
/// The tone's strength as `strength` measures it: `write_tone`'s amplitude, halved.
const TONE_LEVEL: f32 = 8000.0 / 32768.0 / 2.0;
/// What `pw-record` records at.
const RATE: usize = 48_000;
/// A tenth of a second, in samples: 44 cycles of the sound and 100 of the voice.
const WINDOW: usize = RATE / 10;
/// Windows of a sound a stall of a starved PipeWire thread on a busy test machine may cost:
/// the backlog drops what waited too long (by design), seen as up to 6 of 20.
const LOST_WINDOWS: usize = 7;

static GRAPH: Mutex<()> = Mutex::new(());

/// The sound's and the voice's strength in each window of `samples`.
fn windows(samples: &[f32]) -> Vec<(f32, f32)> {
    samples
        .as_chunks::<WINDOW>()
        .0
        .iter()
        .map(|w| {
            let at = |hz| strength(w, RATE as f32, hz);
            (at(SOUND_HZ), at(VOICE_HZ))
        })
        .collect()
}

/// How strong `hz` is in `samples`, on average over its windows.
fn mean_strength(samples: &[f32], hz: f32) -> f32 {
    let windows = samples.as_chunks::<WINDOW>().0;
    windows
        .iter()
        .map(|w| strength(w, RATE as f32, hz))
        .sum::<f32>()
        / windows.len() as f32
}

/// The middle one of `values` (none: 0).
fn median(values: impl Iterator<Item = f32>) -> f32 {
    let mut values: Vec<f32> = values.collect();
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// `windows` as a table for a failure message: sound/voice per tenth of a second.
fn table(windows: &[(f32, f32)]) -> String {
    windows
        .iter()
        .map(|(s, v)| format!("{s:.4}/{v:.4}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The virtual mic recorded (48 kHz mono) by `pw-record` into a folder's `clip.wav`.
struct Recorder {
    clip: PathBuf,
    child: Killed,
    /// Samples recorded before the real mic was heard: not part of the timeline.
    from: usize,
}

impl Recorder {
    /// Starts recording into `dir`'s `clip.wav`; returns once the stand-in real mic is heard
    /// in it, where the test's timeline starts.
    fn start(dir: &Path) -> Recorder {
        let child = Command::new("pw-record")
            .args(["--target", "ez-soundboard-mic", "--rate", "48000"])
            .args(["--channels", "1", "--format", "s16"])
            .arg(dir.join("clip.wav"))
            .spawn()
            .unwrap();
        let clip = dir.join("clip.wav");
        let mut from = 0;
        wait_until("the real mic heard on the recorded virtual mic", || {
            let samples = wav_samples(&clip);
            from = samples.len();
            from >= WINDOW
                && strength(&samples[from - WINDOW..], RATE as f32, VOICE_HZ)
                    > 0.5 * VOICE_VOLUME * TONE_LEVEL
        });
        Recorder {
            clip,
            child: Killed(child),
            from,
        }
    }

    /// Everything recorded so far.
    fn samples(&self) -> Vec<f32> {
        wav_samples(&self.clip)
    }

    /// Waits until `seconds` more are recorded.
    fn wait(&self, seconds: f32) {
        let until = self.samples().len() + (seconds * RATE as f32) as usize;
        wait_until(&format!("{seconds} s more recorded"), || {
            self.samples().len() >= until
        });
    }

    /// Stops the recorder; what it recorded since the real mic was heard.
    fn stop(mut self) -> Vec<f32> {
        let _ = self.child.0.kill();
        let _ = self.child.0.wait();
        let mut samples = self.samples();
        samples.drain(..self.from.min(samples.len()));
        assert!(
            samples.len() > RATE,
            "only {} samples recorded",
            samples.len()
        );
        samples
    }
}

/// The app on a board of `sound_seconds` of the sound tone, with `settings` as its
/// config's `[settings]`, while the stand-in real mic speaks. Holds the graph's turn.
struct Board {
    dir: PathBuf,
    app: Killed,
    _voice: Killed,
    _x: Xvfb,
    _turn: MutexGuard<'static, ()>,
}

/// The graph's turn, once the last test's node is gone.
fn take_turn() -> MutexGuard<'static, ()> {
    let turn = GRAPH.lock().unwrap_or_else(|e| e.into_inner());
    wait_until("the last test's node gone", || {
        !pw("pw-dump", &[]).contains("ez-soundboard")
    });
    turn
}

/// A fresh folder for test `name`, with `sounds/tone.wav` (`sound_seconds` of the sound
/// tone) and `voice.wav` (what the stand-in real mic says).
fn test_dir(name: &str, sound_seconds: u32) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ezsb-vmic-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("run")).unwrap();
    std::fs::create_dir_all(dir.join("sounds")).unwrap();
    write_tone(&dir.join("sounds/tone.wav"), SOUND_HZ, sound_seconds);
    write_tone(&dir.join("voice.wav"), VOICE_HZ, 60);
    dir
}

fn wait_for_the_node() {
    wait_until("the node in pw-dump", || {
        pw("pw-dump", &[]).contains("\"node.name\": \"ez-soundboard-mic\"")
    });
}

/// The stand-in real mic speaks `dir`'s voice tone.
fn speak(dir: &Path) -> Killed {
    Killed(
        Command::new("pw-play")
            .args(["--target", "ezsb-test-mic-input", "--volume"])
            .arg(VOICE_VOLUME.to_string())
            .arg(dir.join("voice.wav"))
            .spawn()
            .unwrap(),
    )
}

impl Board {
    fn start(name: &str, sound_seconds: u32, settings: &str) -> Board {
        let turn = take_turn();
        let dir = test_dir(name, sound_seconds);
        std::fs::write(
            dir.join("config.toml"),
            format!("version = 1\n\n[settings]\n{settings}\n"),
        )
        .unwrap();

        let x = Xvfb::start();
        let mut cmd = Command::new(BIN);
        cmd.args(["--output", "null", "--folder"])
            .arg(dir.join("sounds"))
            .arg("--config")
            .arg(dir.join("config.toml"))
            .env("DISPLAY", &x.display)
            .env_remove("WAYLAND_DISPLAY")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        app_env(&mut cmd, &dir);
        let app = Killed(cmd.spawn().expect("binary runs"));

        // The node is there while the app runs.
        wait_for_the_node();
        let voice = speak(&dir);
        Board {
            dir,
            app,
            _voice: voice,
            _x: x,
            _turn: turn,
        }
    }

    /// Plays the sound tone over the app's socket.
    fn play(&self) {
        let mut play = Command::new(BIN);
        play.args(["play", "tone"]);
        app_env(&mut play, &self.dir);
        let out = play.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn record(&self) -> Recorder {
        Recorder::start(&self.dir)
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn app_env(c: &mut Command, dir: &Path) {
    c.env("XDG_RUNTIME_DIR", dir.join("run"))
        .env("PIPEWIRE_RUNTIME_DIR", pipewire_dir());
}

#[test]
fn the_virtual_mic_carries_sounds_and_the_real_mic_and_goes_with_the_app() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    // With the voice muting off, the voice goes in with the sound.
    let mut board = Board::start("both", 10, "mute_voice = false");
    let rec = board.record();
    rec.wait(0.5);
    board.play();
    rec.wait(3.0);
    let links = pw("pw-link", &["-l"]);
    let samples = rec.stop();

    // From where the sound starts.
    let all = windows(&samples);
    let Some(first) = all.iter().position(|w| w.0 > 0.5 * TONE_LEVEL) else {
        panic!(
            "the sound never reached the virtual mic: {}\n{links}",
            table(&all)
        );
    };
    let samples = &samples[first * WINDOW..];
    let all = &all[first..];
    // Measured a tenth of a second at a time, never over the whole clip: frames the backlog
    // drops on a busy machine shift the tone's phase, and a measure across such a jump
    // cancels itself out (a whole-clip peak once read the full-level sound as almost none).
    let peak = (100..2000)
        .step_by(10)
        .map(|hz| (hz, mean_strength(samples, hz as f32)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    let voice = mean_strength(samples, VOICE_HZ);
    let noise = mean_strength(samples, 700.0);
    assert!(
        (peak.0 as f32 - SOUND_HZ).abs() <= 10.0,
        "the peak is at {} Hz, not {SOUND_HZ} Hz (voice {voice}): {}\n{links}",
        peak.0,
        table(all)
    );
    // Near the level written in most tenths of a second: a lost share of the sound on the mic
    // bus, or a gap in every buffer, lowers them all. A rare stall of a starved PipeWire
    // thread on a busy test machine drops a few (the backlog drops what waits too long, by
    // design), so the middle tenth counts.
    let middle = median(all.iter().map(|w| w.0));
    assert!(
        middle > 0.8 * TONE_LEVEL,
        "the sound is too weak: {middle} of {TONE_LEVEL}: {}\n{links}",
        table(all)
    );
    assert!(
        voice > 10.0 * noise,
        "the real mic isn't heard: {voice} vs {noise}\n{links}"
    );

    // Killed hard, the app leaves no node and no link behind.
    assert!(
        links.contains("ez-soundboard-mic"),
        "no link from the virtual mic:\n{links}"
    );
    let _ = board.app.0.kill();
    let _ = board.app.0.wait();
    wait_until("the node and links gone", || {
        !pw("pw-dump", &[]).contains("ez-soundboard")
            && !pw("pw-link", &["-l"]).contains("ez-soundboard")
    });
}

/// The state `pw-dump` gives the app's real-mic capture node ("running", "idle", ...).
fn real_mic_capture_state() -> String {
    let dump: serde_yaml_ng::Value = serde_yaml_ng::from_str(&pw("pw-dump", &[])).unwrap();
    let objects = dump.as_sequence().cloned().unwrap_or_default();
    objects
        .iter()
        .map(|o| &o["info"])
        .find(|info| info["props"]["node.name"].as_str() == Some("ez-soundboard-real-mic"))
        .and_then(|info| info["state"].as_str())
        .unwrap_or("absent")
        .to_string()
}

#[test]
fn the_real_mic_is_captured_only_while_the_virtual_mic_is_recorded_from() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let board = Board::start("recorded", 1, "mute_voice = false");
    wait_until("the real-mic capture node there", || {
        real_mic_capture_state() != "absent"
    });
    let idle = real_mic_capture_state();
    assert_ne!(idle, "running", "captured with no recorder");

    let rec = board.record();
    wait_until("the real-mic capture running while recorded", || {
        real_mic_capture_state() == "running"
    });

    rec.wait(1.5);
    rec.stop();
    wait_until(
        "the real-mic capture idle again once the recorder stops",
        || real_mic_capture_state() != "running",
    );
}

#[test]
fn with_mute_voice_on_the_real_mic_is_silent_while_a_sound_plays_and_heard_after() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let board = Board::start("mute", 2, "mute_voice = true");
    let rec = board.record();
    // The voice alone, then two seconds of sound, then the voice alone again.
    rec.wait(1.5);
    board.play();
    rec.wait(4.0);
    assert_voice_out_while_sounding(&rec.stop(), 20);
}

/// In `samples` (the virtual mic, from where the voice is heard): the voice alone, then
/// about `sound_windows` windows of the sound with no voice in them past where it starts
/// and ends, then the voice back.
fn assert_voice_out_while_sounding(samples: &[f32], sound_windows: usize) {
    let windows = windows(samples);
    let table = || table(&windows);
    // A sound starved on a busy machine still sounds, weaker: it counts from a tenth of its
    // level, far above the trace of it a window of voice alone holds.
    let sounding: Vec<usize> = (0..windows.len())
        .filter(|&i| windows[i].0 > 0.1 * TONE_LEVEL)
        .collect();
    let (Some(&first), Some(&last)) = (sounding.first(), sounding.last()) else {
        panic!("the sound never reached the virtual mic: {}", table());
    };
    assert!(
        last - first + 1 + LOST_WINDOWS >= sound_windows,
        "the sound played {} windows, not about {sound_windows}: {}",
        last - first + 1,
        table()
    );
    assert!(first >= 5, "the sound came too early: {}", table());

    // The voice before the sound sets the level to compare against: its middle window, as
    // a starved capture of the real mic on a busy machine leaves gaps in a few.
    let before = median(windows[..first - 2].iter().map(|w| w.1));
    assert!(
        before > 0.5 * VOICE_VOLUME * TONE_LEVEL,
        "the real mic isn't heard before: {}",
        table()
    );
    // Inside the sound, past the windows where it starts and ends, the voice is gone.
    for (i, (_, voice)) in windows.iter().enumerate().take(last - 1).skip(first + 2) {
        assert!(
            *voice < 0.05 * before,
            "window {i}: the voice is heard while the sound plays ({voice} vs {before}): {}",
            table()
        );
    }
    // After the last sound, it is back: in the middle of the first five windows and of all.
    let after = windows.get(last + 3..).unwrap_or_default();
    assert!(
        after.len() >= 5,
        "too little recorded after the sound: {}",
        table()
    );
    for (what, part) in [("at once", &after[..5]), ("for good", after)] {
        let voice = median(part.iter().map(|w| w.1));
        assert!(
            voice > 0.5 * before,
            "the voice isn't back {what} after the sound ({voice} vs {before}): {}",
            table()
        );
    }
}

/// The app's audio side in this process, built as `main` builds it (an engine on the null
/// output feeding the virtual mic), so the test can switch the output device mid-sound.
#[test]
fn with_mute_voice_on_a_device_switch_mid_sound_lets_no_voice_through() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let _turn = take_turn();
    let dir = test_dir("switch", 4);
    let tone = dir.join("sounds/tone.wav");
    let mut engine = Engine::new(Box::new(NullOutput::new(ez_soundboard::NULL_RATE)));
    let tap = MicTap::new();
    engine.set_mute_voice(true);
    engine.set_mic_tap(tap.clone());
    let _mic = VirtualMic::start(
        tap,
        Arc::new(|| {}),
        DefaultMic {
            state: None,
            take: false,
        },
    )
    .expect("the virtual mic starts");
    wait_for_the_node();
    let _voice = speak(&dir);
    let rec = Recorder::start(&dir);

    // The voice alone, then a four-second sound, switched to another device after one and
    // a half: the switch closes the output, its mixer goes and the sound ends there (the
    // app's way when its output setting changes). Then the voice alone again, which a sound
    // still playing would leave too few windows for.
    rec.wait(1.5);
    engine.play(&tone).expect("the tone plays");
    rec.wait(1.5);
    engine.set_output_device(Some("second".into()));
    rec.wait(2.0);
    let samples = rec.stop();
    let _ = std::fs::remove_dir_all(&dir);
    assert_voice_out_while_sounding(&samples, 15);
}
