//! The main journeys end to end, in the real window as a person goes through them: the
//! binary under its own Xvfb, its buttons found by their labels (as a screen reader reads
//! them, `support/desktop.rs`) and clicked with the mouse, text typed on the keyboard, and
//! what plays recorded on the "ez-soundboard mic" node of the headless PipeWire of
//! `scripts/pipewire-session.sh` (AGENTS.md "Run and test"). Journeys that end in a sound
//! do nothing without that session (`EZSB_PIPEWIRE` unset).
//!
//! There is one graph and one "ez-soundboard-mic" node name, so the tests take turns. Each
//! sound is a tone of its own pitch, so the recording tells which one played.

#![cfg(target_os = "linux")]

mod common;
#[path = "support/desktop.rs"]
mod desktop;
#[path = "support/tray_host.rs"]
mod tray_host;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};

use common::pipewire::{in_session, pipewire_dir, pw, strength, wav_samples, Killed};
use common::{wait_until, write_tone, Xvfb};
use desktop::Desktop;
use ezsb_core::{ConfigStore, TabConfig};

const BIN: &str = env!("CARGO_BIN_EXE_ez-soundboard");
const WELCOME: &str = "Welcome to ez-soundboard";
const DEFAULT_MIC: &str = "Use ez-soundboard mic as my default microphone";
const AIRHORN_HZ: f32 = 440.0;
const VICTORY_HZ: f32 = 660.0;
/// A tone's strength as `strength` measures it: `write_tone`'s amplitude, halved.
const TONE_LEVEL: f32 = 8000.0 / 32768.0 / 2.0;
/// What `pw-record` records at.
const RATE: usize = 48_000;
/// A tenth of a second, in samples.
const WINDOW: usize = RATE / 10;

static GRAPH: Mutex<()> = Mutex::new(());

/// One journey's place: a folder, an X server, the stand-in desktop and, once started, the
/// app. Holds the graph's turn; the app is killed on drop.
struct Journey {
    app: Option<Killed>,
    desktop: Desktop,
    dir: PathBuf,
    _x: Xvfb,
    _turn: MutexGuard<'static, ()>,
}

impl Journey {
    fn new(name: &str) -> Journey {
        let turn = GRAPH.lock().unwrap_or_else(|e| e.into_inner());
        if in_session() {
            wait_until("the last test's node gone", || {
                !pw("pw-dump", &[]).contains("ez-soundboard")
            });
        }
        let dir = std::env::temp_dir().join(format!("ezsb-journey-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        // Room for the whole window (720 x 480) on the screen.
        let x = Xvfb::with_screen("1024x768x24");
        let desktop = Desktop::start(&dir, &x.display);
        Journey {
            app: None,
            desktop,
            dir,
            _x: x,
            _turn: turn,
        }
    }

    fn config(&self) -> PathBuf {
        self.dir.join("config.toml")
    }

    /// A folder `name` with a 10 s tone per sound, at its pitch.
    fn folder(&self, name: &str, sounds: &[(&str, f32)]) -> PathBuf {
        let folder = self.dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for (sound, hz) in sounds {
            write_tone(&folder.join(format!("{sound}.wav")), *hz, 10);
        }
        folder
    }

    /// A config past the first-run screen with these tabs, that leaves the session's
    /// default mic alone (`default_mic.rs` tests that option).
    fn board(&self, tabs: &[(&str, &Path)]) {
        let mut store = ConfigStore::open(self.config());
        for (name, folder) in tabs {
            store.config_mut().tabs.push(TabConfig {
                name: (*name).into(),
                path: folder.to_path_buf(),
                ..TabConfig::default()
            });
        }
        let settings = &mut store.config_mut().settings;
        settings.first_run_done = true;
        settings.default_mic = false;
        store.save().unwrap();
    }

    /// Starts the app on the config, with no sound card (`--output null`): what it plays
    /// goes to the virtual mic. Soundux's config is looked for in the journey's folder.
    fn start(&mut self) {
        let mut cmd = Command::new(BIN);
        cmd.args(["--output", "null", "--config"])
            .arg(self.config())
            .env("XDG_RUNTIME_DIR", self.dir.join("run"))
            .env("XDG_CONFIG_HOME", self.dir.join("xdg"))
            // The app installs no logger (RUST_LOG does nothing): what it says goes to
            // stderr with eprintln, a panic with its backtrace.
            .env("RUST_BACKTRACE", "1")
            .stdout(Stdio::null())
            // Shown if the test fails.
            .stderr(std::fs::File::create(self.dir.join("app.log")).unwrap());
        if in_session() {
            cmd.env("PIPEWIRE_RUNTIME_DIR", pipewire_dir());
        }
        self.desktop.env(&mut cmd);
        self.app = Some(Killed(cmd.spawn().expect("binary runs")));
    }

    /// Records the virtual mic from now on.
    fn record(&self) -> Mic {
        wait_until("the node in pw-dump", || {
            pw("pw-dump", &[]).contains("\"node.name\": \"ez-soundboard-mic\"")
        });
        let clip = self.dir.join("clip.wav");
        let child = Command::new("pw-record")
            .args(["--target", "ez-soundboard-mic", "--rate", "48000"])
            .args(["--channels", "1", "--format", "s16"])
            .arg(&clip)
            .spawn()
            .unwrap();
        Mic {
            clip,
            _child: Killed(child),
        }
    }
}

impl Drop for Journey {
    fn drop(&mut self) {
        drop(self.app.take());
        if std::thread::panicking() {
            let log = std::fs::read_to_string(self.dir.join("app.log")).unwrap_or_default();
            eprintln!("---- the app's output\n{log}");
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The virtual mic, recorded by `pw-record`.
struct Mic {
    clip: PathBuf,
    _child: Killed,
}

impl Mic {
    /// Waits until a tenth of a second of the recording holds `hz` near a tone's level.
    fn hears(&self, what: &str, hz: f32) {
        wait_until(
            &format!("{what} ({hz} Hz) heard on the virtual mic"),
            || {
                wav_samples(&self.clip)
                    .as_chunks::<WINDOW>()
                    .0
                    .iter()
                    .any(|w| strength(w, RATE as f32, hz) > 0.5 * TONE_LEVEL)
            },
        );
    }
}

#[test]
fn first_start_clicks_through_the_welcome_screen_to_the_board_of_the_chosen_folder() {
    let mut j = Journey::new("first-start");
    let memes = j.folder("Memes", &[("Airhorn", AIRHORN_HZ)]);
    j.desktop.answer_folder_dialog(&memes);
    // A config file not there yet: a first start.
    j.start();

    j.desktop.find_label(WELCOME);
    // Leaves the session's default mic alone (`default_mic.rs` tests the option); saved at
    // once, so the saved config tells the click came through.
    j.desktop.click_label(DEFAULT_MIC);
    let config = j.config();
    wait_until("the option off in the saved config", || {
        config.exists()
            && !ConfigStore::open(config.clone())
                .config()
                .settings
                .default_mic
    });
    j.desktop.click_label("Add folder…");
    j.desktop.find_label("Your sound folders: Memes");
    j.desktop.click_label("Start");

    j.desktop.find_label("Airhorn");
    j.desktop.find_label("Memes");
    assert!(!j.desktop.shows(WELCOME), "the welcome screen is gone");
}

#[test]
fn a_click_on_a_sound_button_is_heard_on_the_virtual_mic() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let mut j = Journey::new("click");
    let memes = j.folder("Memes", &[("Airhorn", AIRHORN_HZ)]);
    j.board(&[("Memes", &memes)]);
    j.start();

    let airhorn = j.desktop.find_label("Airhorn");
    let mic = j.record();
    j.desktop.click(&airhorn);
    mic.hears("Airhorn", AIRHORN_HZ);
}

#[test]
fn a_sound_typed_in_the_search_box_and_clicked_is_heard_on_the_virtual_mic() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let mut j = Journey::new("search");
    let memes = j.folder("Memes", &[("Airhorn", AIRHORN_HZ)]);
    let games = j.folder("Games", &[("Victory", VICTORY_HZ), ("Beep", AIRHORN_HZ)]);
    j.board(&[("Memes", &memes), ("Games", &games)]);
    j.start();

    // Victory is in the tab that isn't shown.
    let search = j.desktop.find("the search box", |w| {
        w.attributes.get("placeholder-text").map(String::as_str) == Some("Search all tabs")
    });
    let mic = j.record();
    j.desktop.click(&search);
    j.desktop.type_text("victory");
    j.desktop.click_label("Victory · Games");
    mic.hears("Victory", VICTORY_HZ);
}

#[test]
fn a_sound_imported_from_soundux_in_settings_is_heard_on_the_virtual_mic() {
    if !in_session() {
        eprintln!("skipped: run under scripts/pipewire-session.sh");
        return;
    }
    let mut j = Journey::new("import");
    let memes = j.folder("Memes", &[("Airhorn", AIRHORN_HZ)]);
    // Soundux's config where Soundux keeps it: Memes, with Airhorn in it.
    let soundux = j.dir.join("xdg/Soundux/config.json");
    std::fs::create_dir_all(soundux.parent().unwrap()).unwrap();
    let memes_json = memes.display();
    std::fs::write(
        &soundux,
        format!(
            r#"{{"data": {{"tabs": [{{"id": 1, "name": "Memes", "path": "{memes_json}",
                "sounds": [{{"id": 1, "name": "Airhorn", "path": "{memes_json}/Airhorn.wav",
                "hotkeys": []}}]}}]}}, "settings": {{}}}}"#
        ),
    )
    .unwrap();
    j.board(&[]);
    j.start();

    j.desktop.click_label("Settings");
    j.desktop.click_label("Import from Soundux");
    j.desktop.find_label("Imported. New tabs: Memes.");
    j.desktop.click_label("Memes");
    let airhorn = j.desktop.find_label("Airhorn");
    let mic = j.record();
    j.desktop.click(&airhorn);
    mic.hears("Airhorn", AIRHORN_HZ);
}
