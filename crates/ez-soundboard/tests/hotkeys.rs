//! Hotkeys in the window, with a fake backend that records what is registered: setting a
//! key in a sound's menu, the stop-all key, the warning for a key already in use, "only for
//! current tab", the way keys arrive shown on the Settings screen, the notice for keys that
//! can't be read or taken, and Super as the backend reports it.

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::{Engine, OfflineHandle, OfflineOutput};
use ezsb_core::{ConfigStore, SoundConfig, TabConfig};
use ezsb_hotkeys::{BackendKind, Hotkey, HotkeyBackend, KeyProblem};

mod support;
use support::wait_for_probe;

const FRAMES: usize = 1024;

/// What the fake backend was last told to listen for, as `Ctrl+B` texts by id.
#[derive(Clone, Default)]
struct Registered(Arc<Mutex<Vec<(u32, String)>>>);

impl Registered {
    fn keys(&self) -> Vec<String> {
        let keys = self.0.lock().unwrap();
        keys.iter().map(|(_, k)| k.clone()).collect()
    }

    /// The id the backend has `key` under.
    fn id(&self, key: &str) -> u32 {
        let keys = self.0.lock().unwrap();
        let found = keys.iter().find(|(_, k)| k == key);
        found
            .unwrap_or_else(|| panic!("{key} not registered: {keys:?}"))
            .0
    }
}

/// The reason the fake backend gives for a key it refuses.
const TAKEN: &str = "another app already uses this combination";

/// Records what it is told to listen for, refuses the keys in `refuse` (as if another app
/// had them) and says Super is held as `super_held` holds (`None`: it can't tell).
struct FakeBackend {
    registered: Registered,
    refuse: Vec<String>,
    super_held: Arc<Mutex<Option<bool>>>,
}

impl HotkeyBackend for FakeBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::X11
    }

    fn set_keys(&mut self, keys: &[(u32, Hotkey)]) -> Vec<KeyProblem> {
        let mut taken = Vec::new();
        let mut problems = Vec::new();
        for (id, key) in keys {
            let key = key.to_string();
            if self.refuse.contains(&key) {
                problems.push(KeyProblem {
                    id: *id,
                    reason: TAKEN.into(),
                });
            } else {
                taken.push((*id, key));
            }
        }
        *self.registered.0.lock().unwrap() = taken;
        problems
    }

    fn held_super(&self) -> Option<bool> {
        *self.super_held.lock().unwrap()
    }
}

struct Board {
    harness: Harness<'static, App>,
    out: OfflineHandle,
    registered: Registered,
    press: Sender<u32>,
    /// What the fake backend says about Super (Super not held at first).
    super_held: Arc<Mutex<Option<bool>>>,
}

impl Board {
    /// The app on the config at `path` with the fake backend.
    fn open(path: &Path) -> Board {
        Board::refusing(path, &[])
    }

    /// The app on the config at `path` with a fake backend that refuses the keys `refuse`.
    fn refusing(path: &Path, refuse: &[&str]) -> Board {
        let (output, out) = OfflineOutput::new(48_000);
        let mut app = App::new(None, Engine::new(Box::new(output)))
            .with_config(ConfigStore::open(path.to_path_buf()))
            .without_first_run();
        let registered = Registered::default();
        let super_held = Arc::new(Mutex::new(Some(false)));
        let (press, presses) = mpsc::channel();
        let backend = FakeBackend {
            registered: registered.clone(),
            refuse: refuse.iter().map(|k| k.to_string()).collect(),
            super_held: super_held.clone(),
        };
        app.set_hotkeys(Box::new(backend), Some(presses));
        let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
        // The saved tabs' sounds are checked in the background from the start.
        wait_for_probe(&mut harness);
        Board {
            harness,
            out,
            registered,
            press,
            super_held,
        }
    }

    /// Presses the registered `key` as the backend would, and gives the loudest sample
    /// heard after it.
    fn press(&mut self, key: &str) -> f32 {
        self.press.send(self.registered.id(key)).unwrap();
        self.harness.run();
        let rendered = self.out.render(FRAMES);
        rendered.local.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.harness.run();
    }

    /// Opens `sound`'s menu and its "Set hotkey" dialog.
    fn set_hotkey_of(&mut self, sound: &str) {
        self.harness.get_by_label(sound).click_secondary();
        self.harness.run();
        self.click("Set hotkey");
    }

    fn type_key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.harness.run();
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("hotkeys-{name}"));
    dir
}

/// A folder `root/<name>` with the sounds `files` (a short tone each).
fn folder(root: &Path, name: &str, files: &[&str]) -> PathBuf {
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for file in files {
        std::fs::copy(&tone, dir.join(file)).unwrap();
    }
    dir
}

/// A tab for [`config`]: its name, folder and the hotkeys of its sounds by file name.
type TabSpec<'a> = (&'a str, &'a Path, &'a [(&'a str, &'a str)]);

/// A config with a saved tab per folder, the sounds' hotkeys and the stop-all key.
fn config(root: &Path, tabs: &[TabSpec], stop: Option<&str>) -> PathBuf {
    let path = root.join("config.toml");
    let mut store = ConfigStore::open(path.clone());
    for (name, folder, keys) in tabs {
        let sounds = keys.iter().map(|(file, key)| SoundConfig {
            hotkey: Some(key.to_string()),
            ..SoundConfig::new(*file)
        });
        store.config_mut().tabs.push(TabConfig {
            name: name.to_string(),
            path: folder.to_path_buf(),
            sounds: sounds.collect(),
            ..TabConfig::default()
        });
    }
    store.config_mut().settings.stop_all_key = stop.map(str::to_owned);
    store.save().unwrap();
    path
}

fn saved_hotkeys(path: &Path) -> Vec<Vec<Option<String>>> {
    let store = ConfigStore::open(path.to_path_buf());
    let tabs = store.config().tabs.iter();
    tabs.map(|t| t.sounds.iter().map(|s| s.hotkey.clone()).collect())
        .collect()
}

#[test]
fn a_key_set_in_the_menu_plays_the_sound_stop_all_stops_it_and_both_come_back() {
    let root = temp("set");
    let sounds = folder(&root, "sounds", &["Beep.wav"]);
    let path = config(&root, &[("Sounds", &sounds, &[])], Some("Ctrl+S"));
    let mut board = Board::open(&path);
    assert_eq!(board.registered.keys(), ["Ctrl+S"]);

    board.set_hotkey_of("Beep");
    assert!(board
        .harness
        .query_by_label_contains("Press the key")
        .is_some());
    assert!(board.registered.keys().is_empty(), "keys go to the dialog");
    board.type_key(Modifiers::CTRL, Key::B);
    assert!(board
        .harness
        .query_by_label_contains("Press the key")
        .is_none());
    assert_eq!(saved_hotkeys(&path), [[Some("Ctrl+B".to_string())]]);
    assert_eq!(board.registered.keys(), ["Ctrl+S", "Ctrl+B"]);

    assert!(board.press("Ctrl+B") > 0.01, "the hotkey plays Beep");
    assert!(board.press("Ctrl+S") < 1e-6, "the stop key stops it");
    drop(board);

    // A new window on the same config listens for the same keys.
    let mut board = Board::open(&path);
    assert_eq!(board.registered.keys(), ["Ctrl+S", "Ctrl+B"]);
    assert!(board.press("Ctrl+B") > 0.01);

    board.harness.get_by_label("Beep").click_secondary();
    board.harness.run();
    assert!(board.harness.query_by_label("Hotkey: Ctrl+B").is_some());
    board.click("Clear hotkey");
    assert_eq!(
        saved_hotkeys(&path),
        Vec::<Vec<Option<String>>>::from([vec![]])
    );
    assert_eq!(board.registered.keys(), ["Ctrl+S"]);
}

#[test]
fn a_key_already_in_use_warns_and_the_dialog_waits_for_another() {
    let root = temp("in-use");
    let sounds = folder(&root, "sounds", &["Beep.wav", "Horn.wav"]);
    let tabs: &[TabSpec] = &[("Sounds", &sounds, &[("Horn.wav", "Ctrl+H")])];
    let path = config(&root, tabs, Some("Ctrl+S"));
    let mut board = Board::open(&path);

    board.set_hotkey_of("Beep");
    board.type_key(Modifiers::CTRL, Key::S);
    assert!(
        board
            .harness
            .query_by_label("Ctrl+S is already the hotkey of Stop all. Press another one.")
            .is_some(),
        "no warning"
    );
    board.type_key(Modifiers::CTRL, Key::H);
    assert!(board
        .harness
        .query_by_label_contains("already the hotkey of Horn")
        .is_some());
    let unchanged = vec![vec![Some("Ctrl+H".to_string())]];
    assert_eq!(saved_hotkeys(&path), unchanged, "nothing taken yet");

    board.type_key(Modifiers::NONE, Key::Escape);
    assert!(board
        .harness
        .query_by_label_contains("Press the key")
        .is_none());
    assert_eq!(saved_hotkeys(&path), unchanged, "cancelled");

    // The stop-all key, set on the Settings screen, may not take a sound's key either.
    board.click("Settings");
    board.click("Set hotkey");
    board.type_key(Modifiers::CTRL, Key::H);
    assert!(board
        .harness
        .query_by_label_contains("already the hotkey of Horn")
        .is_some());
    board.type_key(Modifiers::CTRL | Modifiers::ALT, Key::X);
    let store = ConfigStore::open(path.clone());
    assert_eq!(
        store.config().settings.stop_all_key.as_deref(),
        Some("Ctrl+Alt+X")
    );
}

#[test]
fn with_tab_only_on_only_the_open_tab_listens_and_tabs_may_share_a_key() {
    let root = temp("tab-only");
    let a = folder(&root, "a", &["One.wav"]);
    let b = folder(&root, "b", &["Two.wav", "Three.wav"]);
    let tabs: &[TabSpec] = &[
        ("First", &a, &[("One.wav", "Ctrl+1")]),
        ("Second", &b, &[("Two.wav", "Ctrl+2")]),
    ];
    let path = config(&root, tabs, Some("Ctrl+S"));
    let mut board = Board::open(&path);
    assert_eq!(board.registered.keys(), ["Ctrl+S", "Ctrl+1", "Ctrl+2"]);

    board.click("Settings");
    board.click("Hotkeys only for current tab");
    let store = ConfigStore::open(path.clone());
    assert!(store.config().settings.hotkeys_tab_only, "saved");
    board.click("First");
    assert_eq!(board.registered.keys(), ["Ctrl+S", "Ctrl+1"]);
    board.click("Second");
    assert_eq!(board.registered.keys(), ["Ctrl+S", "Ctrl+2"]);

    // Ctrl+1 is First's: in Second it is free; Ctrl+2 is Second's own, and taken.
    board.set_hotkey_of("Three");
    board.type_key(Modifiers::CTRL, Key::Num2);
    assert!(board
        .harness
        .query_by_label_contains("already the hotkey of Two")
        .is_some());
    board.type_key(Modifiers::CTRL, Key::Num1);
    assert_eq!(board.registered.keys(), ["Ctrl+S", "Ctrl+2", "Ctrl+1"]);
    assert!(board.press("Ctrl+1") > 0.01, "plays Three, Second's sound");
}

#[test]
fn settings_show_how_the_keys_arrive() {
    let root = temp("method");
    let path = config(&root, &[], None);
    let mut board = Board::open(&path);
    board.click("Settings");
    assert!(board
        .harness
        .query_by_label("Hotkeys work through: X11")
        .is_some());

    let app = App::new(None, Engine::new(Box::new(OfflineOutput::new(48_000).0)));
    assert_eq!(app.hotkey_backend(), BackendKind::CommandLine);
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness.get_by_label("Settings").click();
    harness.run();
    harness.get_by_label("Hotkeys work through: Command line only");
    assert!(harness
        .query_by_label_contains("ez-soundboard play")
        .is_some());
}

#[test]
fn an_unreadable_key_is_reported_even_when_it_is_the_only_one() {
    let root = temp("probe-unreadable");
    let sounds = folder(&root, "sounds", &["Beep.wav"]);
    let tabs: &[TabSpec] = &[("Sounds", &sounds, &[("Beep.wav", "Ctrl+NoSuchKey")])];
    let path = config(&root, tabs, None);
    let board = Board::open(&path);
    assert!(
        board
            .harness
            .query_by_label_contains("can't be read")
            .is_some(),
        "no notice for the unreadable hotkey"
    );
}

/// With a readable stop-all key beside it, the same notice shows.
#[test]
fn an_unreadable_key_beside_a_good_one_is_reported() {
    let root = temp("probe-unreadable-2");
    let sounds = folder(&root, "sounds", &["Beep.wav"]);
    let tabs: &[TabSpec] = &[("Sounds", &sounds, &[("Beep.wav", "Ctrl+NoSuchKey")])];
    let path = config(&root, tabs, Some("Ctrl+S"));
    let board = Board::open(&path);
    assert!(board
        .harness
        .query_by_label_contains("can't be read")
        .is_some());
}

#[test]
fn a_key_the_backend_refuses_shows_in_the_notice_and_the_other_keys_still_play() {
    let root = temp("refused");
    let sounds = folder(&root, "sounds", &["Beep.wav", "Horn.wav"]);
    let keys: &[(&str, &str)] = &[("Beep.wav", "Ctrl+B"), ("Horn.wav", "Ctrl+H")];
    let path = config(&root, &[("Sounds", &sounds, keys)], None);
    let mut board = Board::refusing(&path, &["Ctrl+H"]);
    let notice = format!("The hotkey Ctrl+H doesn't work: {TAKEN}.");
    assert!(
        board.harness.query_by_label(&notice).is_some(),
        "no notice for the refused key"
    );
    assert_eq!(board.registered.keys(), ["Ctrl+B"]);
    assert!(board.press("Ctrl+B") > 0.01, "the other key still plays");

    // Dismissed, it stays away when the keys are registered again after the dialog.
    board.click("Dismiss");
    board.set_hotkey_of("Beep");
    board.type_key(Modifiers::NONE, Key::Escape);
    assert_eq!(board.registered.keys(), ["Ctrl+B"]);
    assert!(board.harness.query_by_label(&notice).is_none());
}

#[test]
fn a_key_typed_with_super_held_is_saved_with_super() {
    let root = temp("super");
    let sounds = folder(&root, "sounds", &["Beep.wav"]);
    let path = config(&root, &[("Sounds", &sounds, &[])], None);
    let mut board = Board::open(&path);
    // The window sees no Super on Linux; the backend says it is held.
    *board.super_held.lock().unwrap() = Some(true);
    board.set_hotkey_of("Beep");
    board.type_key(Modifiers::NONE, Key::B);
    assert_eq!(saved_hotkeys(&path), [[Some("Super+B".to_string())]]);
    assert_eq!(board.registered.keys(), ["Super+B"]);
}

#[test]
fn a_key_is_refused_while_the_backend_cant_tell_whether_super_is_held() {
    let root = temp("super-unknown");
    let sounds = folder(&root, "sounds", &["Beep.wav"]);
    let path = config(&root, &[("Sounds", &sounds, &[])], None);
    let mut board = Board::open(&path);
    *board.super_held.lock().unwrap() = None;
    board.set_hotkey_of("Beep");
    board.type_key(Modifiers::NONE, Key::B);
    assert!(board
        .harness
        .query_by_label_contains("Can't tell whether the Super key is held")
        .is_some());
    let none: Vec<Vec<Option<String>>> = vec![vec![]];
    assert_eq!(saved_hotkeys(&path), none, "B alone is not saved");

    // Once it can tell again, the key is taken.
    *board.super_held.lock().unwrap() = Some(false);
    board.type_key(Modifiers::CTRL, Key::B);
    assert_eq!(saved_hotkeys(&path), [[Some("Ctrl+B".to_string())]]);
}
