//! The virtual mic as the system's default microphone, in a real PipeWire graph (the
//! binary under Xvfb with `--output null`, the headless PipeWire + WirePlumber and the
//! stand-in mic "ezsb-test-mic" of `scripts/pipewire-session.sh`). One walk through every
//! phase: the first run, the option off and on, toggled while running, a clean quit (the
//! `quit` socket command, as the window's close button), `kill`, Ctrl+C and a log-out
//! (SIGTERM, SIGINT, SIGHUP: given back at once, like a clean quit), a crash (kill -9)
//! and the next start, the user choosing another default meanwhile, and a corrupt state
//! file. Without that session (`EZSB_PIPEWIRE` unset) the test does nothing.
//!
//! The invariants it checks after each step:
//! 1. While ours is the default, the state file names the default it replaced.
//! 2. A clean quit puts that one back, unless the user chose another meanwhile.
//! 3. After a crash, the next start puts it back first.
//! 4. With the option off (or the first run ahead), the default is never touched.
//! 5. No temporary file stays behind; a missing or corrupt state file changes nothing.

// PipeWire's default microphone and Unix signals: Linux only.
#![cfg(target_os = "linux")]

mod common;

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use common::pipewire::{in_session, pipewire_dir, pw, Killed};
use common::{wait_until, Xvfb};
use ezsb_core::mic_state::{self, MicState};
use ezsb_core::ConfigStore;

const BIN: &str = env!("CARGO_BIN_EXE_ez-soundboard");
const OURS: &str = "ez-soundboard-mic";
/// The stand-in for the user's own mic, the default when the session starts.
const MIC: &str = "ezsb-test-mic";
/// Another mic the user may choose while the app runs.
const MIC2: &str = "ezsb-test-mic-2";
const KEY: &str = "default.configured.audio.source";

/// The configured default source's node name, as PipeWire has it now.
fn configured() -> Option<String> {
    let out = pw("pw-metadata", &["-n", "default", "0", KEY]);
    let line = out.lines().find(|l| l.contains(&format!("key:'{KEY}'")))?;
    let rest = line.split("\"name\"").nth(1)?;
    let start = rest.find('"')? + 1;
    let len = rest[start..].find('"')?;
    Some(rest[start..start + len].to_string())
}

/// Chooses `name` as the default, as the system settings do.
fn choose(name: &str) {
    let value = format!("{{ \"name\": \"{name}\" }}");
    pw(
        "pw-metadata",
        &["-n", "default", "0", KEY, &value, "Spa:String:JSON"],
    );
    wait_until(&format!("{name} chosen"), || {
        configured().as_deref() == Some(name)
    });
}

/// Whether a port of node `from` is linked to a port of node `to`.
fn linked(from: &str, to: &str) -> bool {
    let mut node = String::new();
    for line in pw("pw-link", &["-l"]).lines() {
        if !line.starts_with(char::is_whitespace) {
            node = line.split(':').next().unwrap_or("").to_string();
        } else if node == from
            && line.trim_start().starts_with("|->")
            && line.contains(&format!("{to}:"))
        {
            return true;
        }
    }
    false
}

/// The state file's record of `previous` as the default ours replaced.
fn held(previous: &str) -> Option<MicState> {
    Some(MicState {
        previous: Some(previous.into()),
        ..MicState::default()
    })
}

struct Place {
    dir: PathBuf,
    x: Xvfb,
    starts: u32,
}

impl Place {
    fn config(&self) -> PathBuf {
        self.dir.join("config.toml")
    }

    fn state_file(&self) -> PathBuf {
        self.dir.join("mic-state.toml")
    }

    /// The state file as read (`None`: none there).
    fn state(&self) -> Option<MicState> {
        mic_state::read(&self.state_file()).expect("the state file reads")
    }

    /// Saves the option and the first-run flag, as the app would.
    fn settings(&self, first_run_done: bool, default_mic: bool) {
        let mut store = ConfigStore::open(self.config());
        let s = &mut store.config_mut().settings;
        s.first_run_done = first_run_done;
        s.default_mic = default_mic;
        store.save().unwrap();
    }

    fn env(&self, c: &mut Command) {
        c.env("XDG_RUNTIME_DIR", self.dir.join("run"))
            .env("PIPEWIRE_RUNTIME_DIR", pipewire_dir());
    }

    /// A second launch with `args`.
    fn cli(&self, args: &[&str]) -> Output {
        let mut c = Command::new(BIN);
        c.args(args);
        self.env(&mut c);
        c.output().expect("binary runs")
    }

    /// Starts the app and waits until its virtual mic and its socket are there.
    fn start(&mut self) -> Killed {
        self.starts += 1;
        let log = std::fs::File::create(self.dir.join(format!("app-{}.log", self.starts)));
        let mut c = Command::new(BIN);
        c.args(["--output", "null", "--config"])
            .arg(self.config())
            .env("DISPLAY", &self.x.display)
            .env_remove("WAYLAND_DISPLAY")
            .stdout(Stdio::null())
            .stderr(log.map_or(Stdio::null(), Stdio::from));
        self.env(&mut c);
        let app = Killed(c.spawn().expect("binary runs"));
        wait_until("the app answers", || self.cli(&["status"]).status.success());
        wait_until("the virtual mic node", || {
            pw("pw-dump", &[]).contains(&format!("\"node.name\": \"{OURS}\""))
        });
        app
    }

    /// Quits the app as its close button does, and waits until it has ended.
    fn quit(&self, mut app: Killed) {
        let _ = self.cli(&["quit"]);
        wait_until("the app ends", || matches!(app.0.try_wait(), Ok(Some(_))));
        self.no_temp_file();
    }

    /// Sends the app `signal` (`TERM`, `INT`, `HUP`) as `kill`, Ctrl+C or a log-out do, and
    /// waits until it has ended: on its own, not killed by the signal.
    fn signal(&self, mut app: Killed, signal: &str) {
        let pid = app.0.id().to_string();
        let sent = Command::new("kill")
            .args([&format!("-{signal}"), &pid])
            .status()
            .expect("kill runs");
        assert!(sent.success(), "kill -{signal} failed");
        let mut ended = None;
        wait_until(&format!("the app ends on SIG{signal}"), || {
            ended = app.0.try_wait().ok().flatten();
            ended.is_some()
        });
        let ended = ended.unwrap();
        assert_eq!(
            ended.signal(),
            None,
            "SIG{signal} ended the app before it cleaned up"
        );
        self.no_temp_file();
    }

    /// Kills the app with no chance to clean up.
    fn crash(&self, app: Killed) {
        drop(app);
        wait_until("the virtual mic gone", || {
            !pw("pw-dump", &[]).contains(&format!("\"node.name\": \"{OURS}\""))
        });
    }

    fn set_option(&self, on: bool) {
        let out = self.cli(&["default-mic", if on { "on" } else { "off" }]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn no_temp_file(&self) {
        assert!(
            !self.dir.join("mic-state.toml.tmp").exists(),
            "a temporary file stayed"
        );
    }

    /// Ours is the default, and the state file names `previous`.
    fn ours_replacing(&self, previous: &str) {
        wait_until("ours the default", || configured().as_deref() == Some(OURS));
        assert_eq!(self.state(), held(previous));
        self.no_temp_file();
    }

    /// `name` is the default and no state file is left. The app removes the file only once
    /// PipeWire confirms the default, so the two are waited for in turn.
    fn restored(&self, name: &str) {
        wait_until(&format!("{name} the default"), || {
            configured().as_deref() == Some(name)
        });
        wait_until("the state file removed", || self.state().is_none());
    }

    /// The default stays `name` a while (nothing changes it).
    fn untouched(&self, name: &str) {
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(configured().as_deref(), Some(name));
    }
}

/// While ours is the default, the voice still comes from `mic`.
fn voice_from(dir: &Path, mic: &str) {
    let _rec = Killed(
        Command::new("pw-record")
            .args(["--target", OURS, "--rate", "48000", "--channels", "1"])
            .arg(dir.join("clip.wav"))
            .spawn()
            .unwrap(),
    );
    wait_until(&format!("{mic} feeding the virtual mic"), || {
        linked(mic, "ez-soundboard-real-mic")
    });
    assert!(
        !linked(OURS, "ez-soundboard-real-mic"),
        "the virtual mic records itself"
    );
}

#[test]
fn the_default_microphone_is_taken_and_given_back_in_every_phase() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let dir = std::env::temp_dir().join(format!("ezsb-default-mic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("run")).unwrap();
    let mut place = Place {
        dir: dir.clone(),
        x: Xvfb::start(),
        starts: 0,
    };
    pw(
        "pw-cli",
        &[
            "create-node",
            "adapter",
            "{ factory.name=support.null-audio-sink node.name=ezsb-test-mic-2 \
             node.description=\"Test Mic 2\" media.class=Audio/Source/Virtual \
             audio.position=[FL FR] object.linger=true }",
        ],
    );
    choose(MIC);

    // The first run is ahead: the option is on, yet nothing changes.
    let app = place.start();
    place.untouched(MIC);
    assert_eq!(place.state(), None);
    place.quit(app);
    place.restored(MIC);

    // First run done, the option off: nothing changes. Turned on while running: ours,
    // with the old default recorded, and the voice still from it. Off: given back.
    place.settings(true, false);
    let app = place.start();
    place.untouched(MIC);
    assert_eq!(place.state(), None);
    place.set_option(true);
    place.ours_replacing(MIC);
    voice_from(&dir, MIC);
    place.set_option(false);
    place.restored(MIC);
    place.set_option(true);
    place.ours_replacing(MIC);
    // A clean quit gives it back; the option stays saved.
    place.quit(app);
    place.restored(MIC);
    assert!(
        ConfigStore::open(place.config())
            .config()
            .settings
            .default_mic
    );

    // Ended by `kill`, Ctrl+C or a log-out: given back as the process ends, with no
    // next start needed.
    for signal in ["TERM", "INT", "HUP"] {
        let app = place.start();
        place.ours_replacing(MIC);
        place.signal(app, signal);
        place.restored(MIC);
    }

    // A crash keeps the record; the next start (the option now off) gives it back first.
    let app = place.start();
    place.ours_replacing(MIC);
    place.crash(app);
    assert_eq!(place.state(), held(MIC), "the record went with the crash");
    place.settings(true, false);
    let app = place.start();
    place.restored(MIC);
    place.untouched(MIC);
    place.quit(app);
    place.restored(MIC);

    // A crash, and the next start with the option on: the record still names the user's
    // mic, never ours.
    place.settings(true, true);
    let app = place.start();
    place.ours_replacing(MIC);
    place.crash(app);
    let app = place.start();
    place.ours_replacing(MIC);
    voice_from(&dir, MIC);
    // The user chooses another mic while the app runs: it stays theirs after the quit.
    choose(MIC2);
    place.quit(app);
    place.restored(MIC2);
    choose(MIC);

    // A corrupt state file, the option off: the default stays and so does the file.
    place.settings(true, false);
    std::fs::write(place.state_file(), "version = 1\nprevious = ").unwrap();
    let app = place.start();
    place.untouched(MIC);
    place.quit(app);
    assert_eq!(configured().as_deref(), Some(MIC));
    assert!(mic_state::read(&place.state_file()).is_err());
    // Ours chosen by hand with no record: nothing to give back, it stays.
    std::fs::remove_file(place.state_file()).unwrap();
    choose(OURS);
    let app = place.start();
    place.untouched(OURS);
    place.quit(app);
    assert_eq!(configured().as_deref(), Some(OURS));
    assert_eq!(place.state(), None);

    choose(MIC);
    drop(place);
    let _ = std::fs::remove_dir_all(&dir);
}
