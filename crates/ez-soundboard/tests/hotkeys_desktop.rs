//! Hotkeys where the app doesn't take the keys itself: the desktop portal (every sound
//! offered with the config's key as a suggestion, the desktop's dialog, a press playing the
//! sound, also with the real portal backend against a mocked portal) and the command line
//! (the reason it fell back, and a command per sound to bind by hand).

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use eframe::egui::OutputCommand;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::{Engine, OfflineHandle, OfflineOutput};
use ezsb_core::{ConfigStore, SoundConfig, TabConfig};
use ezsb_hotkeys::{Action, BackendKind, Hotkey, HotkeyBackend, KeyProblem};

mod support;
use support::wait_for_probe;

/// The hotkeys crate's mocked portal, for the test with the real backend.
#[cfg(all(unix, not(target_os = "macos")))]
#[path = "../../ezsb-hotkeys/tests/support/mock_portal.rs"]
mod mock_portal;

const FRAMES: usize = 1024;

/// A portal as the window sees it: records the actions offered and the dialogs opened;
/// with `trouble`, a portal that stopped working.
#[derive(Clone, Default)]
struct FakePortal {
    actions: Arc<Mutex<Vec<Action>>>,
    configured: Arc<AtomicU32>,
    trouble: Option<String>,
}

impl HotkeyBackend for FakePortal {
    fn kind(&self) -> BackendKind {
        match self.trouble {
            Some(_) => BackendKind::CommandLine,
            None => BackendKind::Portal,
        }
    }

    fn set_keys(&mut self, _keys: &[(u32, Hotkey)]) -> Vec<KeyProblem> {
        Vec::new()
    }

    fn set_actions(&mut self, actions: &[Action]) {
        *self.actions.lock().unwrap() = actions.to_vec();
    }

    fn configure(&mut self) {
        self.configured.fetch_add(1, Ordering::SeqCst);
    }

    fn trouble(&self) -> Option<String> {
        self.trouble.clone()
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("desktop-{name}"));
    dir
}

/// A config with a saved tab per (name, sounds) in `root`, each sound a short tone, with
/// the hotkeys `keys` by file name, the stop-all key `stop` and "only for current tab".
fn config(
    root: &Path,
    tabs: &[(&str, &[&str])],
    keys: &[(&str, &str)],
    stop: Option<&str>,
    tab_only: bool,
) -> PathBuf {
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    let path = root.join("config.toml");
    let mut store = ConfigStore::open(path.clone());
    for (name, files) in tabs {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for file in *files {
            std::fs::copy(&tone, dir.join(file)).unwrap();
        }
        let sounds = keys.iter().filter(|(f, _)| files.contains(f));
        let sounds = sounds.map(|(file, key)| SoundConfig {
            hotkey: Some(key.to_string()),
            ..SoundConfig::new(*file)
        });
        store.config_mut().tabs.push(TabConfig {
            name: name.to_string(),
            path: dir,
            sounds: sounds.collect(),
            ..TabConfig::default()
        });
    }
    store.config_mut().settings.stop_all_key = stop.map(str::to_owned);
    store.config_mut().settings.hotkeys_tab_only = tab_only;
    store.save().unwrap();
    path
}

/// The window on the config at `path` with `backend`; presses go in on the sender.
fn open(
    path: &Path,
    backend: Box<dyn HotkeyBackend>,
    presses: Receiver<u32>,
) -> (Harness<'static, App>, OfflineHandle) {
    let (output, out) = OfflineOutput::new(48_000);
    let mut app = App::new(None, Engine::new(Box::new(output)))
        .with_config(ConfigStore::open(path.to_path_buf()))
        .without_first_run();
    app.set_hotkeys(backend, Some(presses));
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    wait_for_probe(&mut harness);
    (harness, out)
}

fn loudest(out: &OfflineHandle) -> f32 {
    let rendered = out.render(FRAMES);
    rendered.local.iter().fold(0.0, |m, s| m.max(s.abs()))
}

fn on_portal(
    path: &Path,
) -> (
    Harness<'static, App>,
    OfflineHandle,
    FakePortal,
    Sender<u32>,
) {
    let portal = FakePortal::default();
    let (press, presses) = mpsc::channel();
    let (harness, out) = open(path, Box::new(portal.clone()), presses);
    (harness, out, portal, press)
}

#[test]
fn every_sound_is_offered_to_the_desktop_with_the_key_the_config_suggests() {
    let root = temp("offered");
    let keys = [("airhorn.wav", "Ctrl+Shift+A")];
    let tabs: &[(&str, &[&str])] = &[("Memes", &["airhorn.wav", "drums.wav"])];
    let path = config(&root, tabs, &keys, Some("Ctrl+Alt+S"), false);
    let (_harness, _out, portal, _press) = on_portal(&path);
    let actions = portal.actions.lock().unwrap().clone();
    let shown: Vec<(u32, &str, Option<String>)> = actions
        .iter()
        .map(|a| (a.id, a.description.as_str(), a.key.map(|k| k.to_string())))
        .collect();
    assert_eq!(
        shown,
        vec![
            (0, "Stop all", Some("Ctrl+Alt+S".to_owned())),
            (1, "Play airhorn (Memes)", Some("Ctrl+Shift+A".to_owned())),
            (2, "Play drums (Memes)", None),
        ]
    );
    assert_eq!(actions[0].name, "stop-all");
    assert!(actions[1].name.starts_with("sound-"), "{}", actions[1].name);
    assert_ne!(actions[1].name, actions[2].name);
}

#[test]
fn a_press_from_the_desktop_plays_the_sound_and_only_the_open_tab_with_tab_only() {
    let root = temp("press");
    let tabs: &[(&str, &[&str])] = &[("One", &["a.wav"]), ("Two", &["b.wav"])];
    let path = config(&root, tabs, &[], None, true);
    let (mut harness, out, portal, press) = on_portal(&path);
    let id_of = |description: &str| {
        let actions = portal.actions.lock().unwrap();
        actions
            .iter()
            .find(|a| a.description == description)
            .unwrap()
            .id
    };
    press.send(id_of("Play b (Two)")).unwrap();
    harness.run();
    assert_eq!(
        loudest(&out),
        0.0,
        "another tab's key played with tab only on"
    );
    press.send(id_of("Play a (One)")).unwrap();
    harness.run();
    assert!(loudest(&out) > 0.0, "the press played nothing");
}

/// A config in `root` (file `name`) with a tab per (name, folder, volume of `a.wav`), each
/// folder holding `a.wav`, a short tone; hotkeys for every tab.
fn shared_config(root: &Path, name: &str, tabs: &[(&str, &str, u8)]) -> PathBuf {
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    let path = root.join(name);
    let mut store = ConfigStore::open(path.clone());
    for (tab, folder, volume) in tabs {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&tone, dir.join("a.wav")).unwrap();
        store.config_mut().tabs.push(TabConfig {
            name: tab.to_string(),
            path: dir,
            sounds: vec![SoundConfig {
                volume: *volume,
                ..SoundConfig::new("a.wav")
            }],
            ..TabConfig::default()
        });
    }
    store.config_mut().settings.hotkeys_tab_only = false;
    store.save().unwrap();
    path
}

/// The loudest sample after the desktop presses the action `action`, in the window on the
/// config at `path` with the tab `open` open.
fn peak_of_a_press(path: &Path, action: &str, open: &str) -> f32 {
    let (mut harness, out, portal, press) = on_portal(path);
    harness.get_by_label(open).click();
    harness.run();
    let actions = portal.actions.lock().unwrap().clone();
    let id = actions.iter().find(|a| a.description == action).unwrap().id;
    press.send(id).unwrap();
    harness.run();
    loudest(&out)
}

#[test]
fn a_press_plays_a_sound_once_when_two_tabs_show_its_folder() {
    let root = temp("shared");
    // A single play of the file at each volume, from a board with one tab.
    let full = shared_config(&root, "full.toml", &[("Solo", "shared", 100)]);
    let full = peak_of_a_press(&full, "Play a (Solo)", "Solo");
    let quiet = shared_config(&root, "quiet.toml", &[("Solo", "shared", 25)]);
    let quiet = peak_of_a_press(&quiet, "Play a (Solo)", "Solo");
    assert!(full > quiet && quiet > 0.0, "{full} {quiet}");

    // Two tabs on one folder, the file at another volume in each, and a third tab.
    let tabs = &[
        ("One", "shared", 100),
        ("Two", "shared", 25),
        ("Three", "other", 100),
    ];
    let path = shared_config(&root, "config.toml", tabs);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    // One action for the file in both tabs, named after the first.
    let shared = "Play a (One)";
    // The open tab's copy plays, once.
    let peak = peak_of_a_press(&path, shared, "One");
    assert!(near(peak, full), "open One: {peak}, one play {full}");
    let peak = peak_of_a_press(&path, shared, "Two");
    assert!(near(peak, quiet), "open Two: {peak}, one play {quiet}");
    // Neither is open: the first one, once.
    let peak = peak_of_a_press(&path, shared, "Three");
    assert!(near(peak, full), "open Three: {peak}, one play {full}");
}

#[test]
fn set_keys_opens_the_desktops_dialog_not_the_apps() {
    let root = temp("dialog");
    let tabs: &[(&str, &[&str])] = &[("Memes", &["airhorn.wav"])];
    let path = config(&root, tabs, &[], None, false);
    let (mut harness, _out, portal, _press) = on_portal(&path);
    // A sound's own "Set hotkey" goes to the desktop.
    harness.get_by_label("airhorn").click_secondary();
    harness.run();
    harness.get_by_label("Set hotkey").click();
    harness.run();
    assert_eq!(portal.configured.load(Ordering::SeqCst), 1);
    assert!(harness
        .query_by_label("Press the key combination. Escape cancels.")
        .is_none());
    // So does the button on the Settings screen.
    harness.get_by_label("Settings").click();
    harness.run();
    harness.get_by_label("Hotkeys work through: Desktop portal");
    harness.get_by_label("Set keys in the desktop").click();
    harness.run();
    assert_eq!(portal.configured.load(Ordering::SeqCst), 2);
}

#[test]
fn without_a_portal_settings_say_why_and_list_a_command_per_sound() {
    let root = temp("commands");
    let tabs: &[(&str, &[&str])] = &[
        ("Memes", &["airhorn.wav", "drum roll.wav"]),
        ("More", &["airhorn.wav"]),
    ];
    let path = config(&root, tabs, &[], None, false);
    let why = "Wayland hotkeys can't start: the desktop portal has no global shortcuts";
    let backend = FakePortal {
        trouble: Some(why.into()),
        ..FakePortal::default()
    };
    let (_press, presses) = mpsc::channel();
    let (mut harness, _out) = open(&path, Box::new(backend), presses);
    harness.get_by_label("Settings").click();
    harness.run();
    harness.get_by_label("Hotkeys work through: Command line only");
    harness.get_by_label(&format!("Global keys don't work here: {why}."));
    harness.get_by_label("ez-soundboard stop-all");
    harness.get_by_label("ez-soundboard play airhorn");
    harness.get_by_label("ez-soundboard play 'drum roll'");
    // The second "airhorn" is reached by its id: its name plays the first one.
    harness.get_by_label("ez-soundboard play 1:0");
    harness.get_all_by_label("Copy").next().unwrap().click();
    harness.step();
    let copied =
        harness.output().platform_output.commands.iter().any(
            |c| matches!(c, OutputCommand::CopyText(text) if text == "ez-soundboard stop-all"),
        );
    assert!(copied, "the command wasn't copied");
}

/// The real portal backend against a mocked portal on a private bus: what it registers
/// comes from the board, and the desktop's press plays the sound.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn the_portal_backend_plays_the_sound_the_desktop_says_was_pressed() {
    use mock_portal::{Behaviour, MockPortal, PrivateBus};

    let root = temp("real-portal");
    let tabs: &[(&str, &[&str])] = &[("Memes", &["airhorn.wav"])];
    let path = config(&root, tabs, &[("airhorn.wav", "Ctrl+F1")], None, false);
    let bus = PrivateBus::start();
    let portal = MockPortal::serve(&bus.address, Behaviour::default());
    let (tx, presses) = mpsc::channel();
    let on_press = Arc::new(move |id| {
        let _ = tx.send(id);
    });
    let backend = ezsb_hotkeys::PortalBackend::connect_to(&bus.address, on_press).unwrap();
    let (mut harness, out) = open(&path, Box::new(backend), presses);
    assert!(
        portal.wait_for(|seen| !seen.binds.is_empty()),
        "nothing bound"
    );
    let asked = portal.seen().binds[0].1.clone();
    let airhorn = asked
        .iter()
        .find(|a| a.description == "Play airhorn (Memes)");
    let airhorn = airhorn.expect("the sound is offered");
    assert_eq!(airhorn.preferred.as_deref(), Some("CTRL+F1"));
    portal.activate(&airhorn.id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut heard = 0.0;
    while heard == 0.0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
        harness.step();
        heard = loudest(&out);
    }
    assert!(heard > 0.0, "the desktop's press played nothing");
}
