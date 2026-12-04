//! The first-run screen: shown once on a new config, it sets the default-mic option and adds
//! the first sound folder; it can be shown again from Settings.
//!
//! The option shows only where there is a virtual mic (`HAS_MIC`): Linux and, since #62,
//! Windows. The tests that tick it run on Linux; the rest everywhere.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui;
use egui::accesskit::Toggled;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_core::ConfigStore;

mod support;
use support::wait_for_probe;

const WELCOME: &str = "Welcome to ez-soundboard";
const OPTION: &str = "Use ez-soundboard mic as my default microphone";

fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("first-run-{name}"));
    dir
}

/// A folder `root/<name>` with one sound in it.
fn sound_folder(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    std::fs::copy(tone, dir.join("Airhorn.wav")).unwrap();
    dir
}

/// The window on the config at `config`; the folder dialog answers `pick` once.
fn harness(config: &Path, pick: Option<&Path>) -> Harness<'static, App> {
    let mut app = App::default().with_config(ConfigStore::open(config.to_path_buf()));
    let mut pick = pick.map(Path::to_path_buf);
    app.set_folder_picker(Box::new(move || {
        let (send, receive) = mpsc::channel();
        send.send(pick.take()).unwrap();
        receive
    }));
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    harness.run();
    harness
}

fn saved(config: &Path) -> ezsb_core::AudioSettings {
    ConfigStore::open(config.to_path_buf())
        .config()
        .settings
        .clone()
}

fn ticked(harness: &Harness<App>, label: &str) -> bool {
    harness.get_by_label(label).accesskit_node().toggled() == Some(Toggled::True)
}

fn click(harness: &mut Harness<App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
}

/// Clicks "Add folder…": the new tab's sounds are checked in the background, so this waits
/// for that to settle.
fn add_folder(harness: &mut Harness<App>) {
    harness.get_by_label("Add folder…").click();
    wait_for_probe(harness);
}

#[cfg(target_os = "linux")]
#[test]
fn a_new_config_shows_the_first_run_screen_once() {
    let dir = temp("once");
    let config = dir.join("config.toml");
    let mut h = harness(&config, None);
    h.get_by_label(WELCOME);
    assert!(ticked(&h, OPTION), "the option is on by default");
    assert!(
        h.query_by_label("Settings").is_none(),
        "the welcome screen stands alone: no tab bar"
    );

    click(&mut h, "Start");
    assert!(h.query_by_label(WELCOME).is_none());
    h.get_by_label("Settings");
    let settings = saved(&config);
    assert!(settings.first_run_done && settings.default_mic);

    let h = harness(&config, None);
    assert!(h.query_by_label(WELCOME).is_none(), "shown only once");
    h.get_by_label("Settings");
}

#[cfg(target_os = "linux")]
#[test]
fn the_option_can_be_turned_off_on_the_first_run_screen() {
    let dir = temp("off");
    let config = dir.join("config.toml");
    let mut h = harness(&config, None);
    click(&mut h, OPTION);
    assert!(!ticked(&h, OPTION));
    assert!(!saved(&config).default_mic, "saved at once");
    click(&mut h, "Start");
    let settings = saved(&config);
    assert!(settings.first_run_done && !settings.default_mic);
}

#[test]
fn the_first_sound_folder_is_added_from_the_first_run_screen() {
    let dir = temp("folder");
    let config = dir.join("config.toml");
    let folder = sound_folder(&dir, "Memes");
    let mut h = harness(&config, Some(&folder));
    add_folder(&mut h);
    h.get_by_label(WELCOME);
    h.get_by_label("Your sound folders: Memes");
    assert_eq!(
        ConfigStore::open(config.clone()).config().tabs.len(),
        1,
        "the folder is saved as a tab"
    );
    click(&mut h, "Start");
    h.get_by_label("Memes");
    h.get_by_label("Airhorn");
}

#[test]
fn a_folder_that_cant_be_read_says_why_on_the_first_run_screen() {
    let dir = temp("unreadable");
    let config = dir.join("config.toml");
    let missing = dir.join("gone");
    let mut h = harness(&config, Some(&missing));
    click(&mut h, "Add folder…");
    h.get_by_label(WELCOME);
    h.get_by_label_contains("Can't read the folder");
    assert!(h.query_by_label_contains("Your sound folders").is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn the_first_run_screen_can_be_shown_again_from_settings() {
    let dir = temp("again");
    let config = dir.join("config.toml");
    let mut store = ConfigStore::open(config.clone());
    store.config_mut().settings.first_run_done = true;
    store.save().unwrap();
    let mut h = harness(&config, None);
    click(&mut h, "Settings");
    assert!(ticked(&h, OPTION), "the option is in Settings too");
    click(&mut h, "Show the welcome screen again");
    h.get_by_label(WELCOME);
    click(&mut h, "Start");
    assert!(h.query_by_label(WELCOME).is_none());
    assert!(saved(&config).first_run_done);
}

/// Windows without VB-CABLE: the welcome screen says where to get it.
#[test]
fn the_first_run_screen_explains_a_missing_vb_cable() {
    let dir = temp("cable");
    let status = ezsb_audio::virtual_mic::MicStatus {
        cable_missing: true,
        ..Default::default()
    };
    let app = App::default()
        .with_config(ConfigStore::open(dir.join("config.toml")))
        .with_mic_status(std::sync::Arc::new(std::sync::Mutex::new(status)));
    let mut h = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    h.run();
    h.get_by_label(WELCOME);
    h.get_by_label_contains("needs VB-CABLE");
    h.get_by_label("vb-audio.com/Cable");
}

#[test]
fn a_window_without_a_config_does_not_greet() {
    // Nothing could remember that it was seen, so it would greet at every start.
    let mut h = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), App::default());
    h.run();
    assert!(h.query_by_label(WELCOME).is_none());
    assert!(h.state().first_run_pending());
}
