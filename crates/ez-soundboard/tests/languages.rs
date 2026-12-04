//! The window's language: chosen on the Settings screen, it relabels the window at once
//! and comes back after a restart.
//!
//! The language is one setting for the whole process (rust-i18n's), so these tests take
//! turns and put English back when they end; the other test files never change it.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_core::i18n::{self, LANGUAGES};
use ezsb_core::ConfigStore;

mod support;
use support::wait_for_probe;

static TURN: Mutex<()> = Mutex::new(());

/// Holds this test's turn and puts English back when the test ends, passed or failed.
struct English(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Drop for English {
    fn drop(&mut self) {
        i18n::set_language(i18n::ENGLISH);
    }
}

fn my_turn() -> English {
    English(TURN.lock().unwrap_or_else(|e| e.into_inner()))
}

fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("lang-{name}"));
    dir
}

/// The app on the config at `config`, with one saved tab of `folder`.
fn harness(config: &Path) -> Harness<'static, App> {
    let app = App::default()
        .with_config(ConfigStore::open(config.to_path_buf()))
        .without_first_run();
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    // Saved tabs' sounds are checked in the background from the start.
    wait_for_probe(&mut harness);
    harness
}

/// A config with a tab "Sounds" of an empty folder.
fn config_with_tab(dir: &Path) -> PathBuf {
    let folder = dir.join("sounds");
    std::fs::create_dir_all(&folder).unwrap();
    let config = dir.join("config.toml");
    let text = format!("version = 1\n\n[[tabs]]\nname = \"Sounds\"\npath = {folder:?}\n");
    std::fs::write(&config, text).unwrap();
    config
}

fn ja(key: &str) -> String {
    let text = i18n::tr_in("ja", key).into_owned();
    assert_ne!(text, i18n::tr_in("en", key), "{key} has no Japanese");
    text
}

/// Opens Settings and picks `entry` in the language list.
fn choose(harness: &mut Harness<'static, App>, settings: &str, entry: &str) {
    harness.get_by_label(settings).click();
    harness.run();
    harness.get_by_label("Language").click();
    harness.run();
    // The list scrolls: an entry far down is clicked once it is in view.
    harness.get_by_label(entry).scroll_to_me();
    harness.run();
    harness.get_by_label(entry).click();
    harness.run();
}

#[test]
fn choosing_japanese_relabels_the_window_and_survives_a_restart() {
    let _turn = my_turn();
    let dir = temp("switch");
    let config = config_with_tab(&dir);

    let mut harness = harness(&config);
    harness.run();
    harness.get_by_label("Refresh");
    choose(&mut harness, "Settings", "Japanese");

    // The tab bar, drawn before the list in the same frame, is relabelled too.
    // The tab and the screen's heading.
    assert_eq!(harness.query_all_by_label(&ja("tabs.settings")).count(), 2);
    assert!(harness.query_by_label("Settings").is_none());
    // Settings' own strings too: the close-to-tray box takes Soundux's "minimize to tray".
    harness.get_by_label(&ja("settings.close_to_tray"));
    assert!(harness.query_by_label("Close to tray").is_none());
    // Strings Soundux has no Japanese for read in English.
    harness.get_by_label("About");
    harness.get_by_label("Language");
    // The list names the language in itself now that its font is loaded (when the system
    // has one; the dev container does).
    harness.get_by_label("Sounds").click();
    harness.run();
    harness.get_by_label(&ja("common.refresh"));
    harness.get_by_label(&ja("controls.you_hear"));
    assert!(harness.query_by_label("Refresh").is_none());

    let saved = ConfigStore::open(config.clone());
    assert_eq!(saved.config().settings.language.as_deref(), Some("ja"));
    drop(harness);

    // A restart: a new window on the same config starts in Japanese.
    i18n::set_language(i18n::ENGLISH);
    let mut harness = self::harness(&config);
    harness.run();
    harness.get_by_label(&ja("common.refresh"));
    assert_eq!(harness.state().language().tag, "ja");

    // Back to the system's language (English for tests, whatever the machine's).
    let settings = ja("tabs.settings");
    choose(&mut harness, &settings, "System language (English)");
    assert_eq!(harness.query_all_by_label("Settings").count(), 2);
    let saved = ConfigStore::open(config);
    assert_eq!(saved.config().settings.language, None);
}

#[test]
fn every_language_is_in_the_list() {
    let _turn = my_turn();
    let dir = temp("list");
    let mut harness = harness(&dir.join("config.toml"));
    harness.run();
    harness.get_by_label("Settings").click();
    harness.run();
    let list = harness.get_by_label("Language");
    assert_eq!(list.value().as_deref(), Some("System language (English)"));
    list.click();
    harness.run();
    // Scripts egui's font lacks are named in English until their font is loaded.
    for language in &LANGUAGES {
        let name = if language.font.is_some() {
            language.english
        } else {
            language.native
        };
        assert!(
            harness.query_by_label(name).is_some(),
            "{} is not in the list as {name}",
            language.tag
        );
    }
    assert_eq!(harness.state().language().tag, "en");
}

#[test]
fn a_new_window_starts_in_english_without_a_choice() {
    let _turn = my_turn();
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), App::default());
    harness.run();
    assert_eq!(harness.state().language().tag, "en");
    harness.get_by_label("Settings");
    assert_eq!(i18n::language(), "en");
}
