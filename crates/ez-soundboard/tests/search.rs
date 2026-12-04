//! Search across every tab and favourites: typing shows matches from all tabs, a click
//! plays one; stars added from a sound's right-click menu show in the Favourites view and
//! come back after a restart.

mod common;

use common::peak;
use std::path::{Path, PathBuf};

use eframe::egui;
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::{Engine, OfflineHandle, OfflineOutput};
use ezsb_core::{ConfigStore, SoundConfig, TabConfig};

mod support;
use support::wait_for_probe;

/// A fresh temp folder for one test.
fn temp(name: &str) -> PathBuf {
    let dir = common::fresh_dir(&format!("search-{name}"));
    dir
}

/// A sound folder `root/<name>` with copies of the test tone named `files`.
fn folder(root: &Path, name: &str, files: &[&str]) -> PathBuf {
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/tone.wav");
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for file in files {
        std::fs::copy(&tone, dir.join(file)).unwrap();
    }
    dir
}

/// A config at `root/config.toml` with two tabs: "Memes" (shown first) and "Games".
fn two_tabs(root: &Path) -> PathBuf {
    let memes = folder(root, "memes", &["Air horn.wav", "Beep.wav"]);
    let games = folder(root, "games", &["Air horn.wav", "Victory.wav"]);
    let config = root.join("config.toml");
    let mut store = ConfigStore::open(config.clone());
    for (name, path) in [("Memes", memes), ("Games", games)] {
        store.config_mut().tabs.push(TabConfig {
            name: name.into(),
            path,
            ..TabConfig::default()
        });
    }
    store.save().unwrap();
    config
}

/// The app on the config at `config`, playing into an offline output.
fn app(config: &Path) -> (Harness<'static, App>, OfflineHandle) {
    let (output, handle) = OfflineOutput::new(48_000);
    let app = App::new(None, Engine::new(Box::new(output)))
        .with_config(ConfigStore::open(config.to_path_buf()))
        .without_first_run();
    let mut harness = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    // The saved tabs' sounds are checked in the background from the start.
    wait_for_probe(&mut harness);
    (harness, handle)
}

/// The search box: the text field with the search hint.
fn search_box<'a>() -> By<'a> {
    By::new().predicate(|node| node.placeholder() == Some("Search all tabs"))
}

fn search(harness: &mut Harness<App>, query: &str) {
    harness.get(search_box()).click();
    harness.run();
    harness.get(search_box()).type_text(query);
    harness.run();
}

/// Opens the right-click menu of the sound button `label` and picks `item`.
fn sound_menu(harness: &mut Harness<App>, label: &str, item: &str) {
    harness.get_by_label(label).click_secondary();
    harness.run();
    harness.get_by_label(item).click();
    harness.run();
}

fn open_favourites(harness: &mut Harness<App>) {
    harness.get_by_label("★ Favourites").click();
    harness.run();
}

/// The per-sound settings saved for each tab.
fn saved_sounds(config: &Path) -> Vec<Vec<SoundConfig>> {
    let store = ConfigStore::open(config.to_path_buf());
    store
        .config()
        .tabs
        .iter()
        .map(|t| t.sounds.clone())
        .collect()
}

#[test]
fn typing_finds_sounds_in_every_tab_and_a_click_plays_one() {
    let root = temp("type");
    let (mut harness, out) = app(&two_tabs(&root));
    harness.get_by_label("Beep");

    // A typo, and the sound is in the tab that isn't shown.
    search(&mut harness, "victroy");
    harness.get_by_label("1 match");
    assert!(harness.query_by_label("Beep").is_none());
    assert!(harness.query_by_label("Air horn · Memes").is_none());
    assert!(!out.is_open(), "searching plays nothing");
    harness.get_by_label("Victory · Games").click();
    harness.run();
    assert!(peak(&out.render(1024).local) > 0.1, "the result plays");

    // Esc clears the box and the board comes back.
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("Beep");
    assert!(harness.query_by_label("Victory · Games").is_none());
    assert_eq!(harness.get(search_box()).value().as_deref(), Some(""));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_name_in_two_tabs_shows_twice_each_naming_its_tab_and_a_miss_says_so() {
    let root = temp("two");
    let (mut harness, _out) = app(&two_tabs(&root));

    search(&mut harness, "horn");
    harness.get_by_label("2 matches");
    harness.get_by_label("Air horn · Memes");
    harness.get_by_label("Air horn · Games");
    assert!(harness.query_by_label("Victory · Games").is_none());

    harness.get_by_label("Clear").click();
    harness.run();
    search(&mut harness, "zzzz");
    harness.get_by_label("No sound matches \"zzzz\".");
    harness.get_by_label("0 matches");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn ctrl_f_puts_the_cursor_in_the_search_box() {
    let root = temp("ctrl-f");
    let (mut harness, _out) = app(&two_tabs(&root));
    assert!(!harness.get(search_box()).is_focused());
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    assert!(harness.get(search_box()).is_focused());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_star_shows_on_the_button_and_in_favourites_and_unstarring_removes_it() {
    let root = temp("star");
    let (mut harness, out) = app(&two_tabs(&root));

    open_favourites(&mut harness);
    harness.get_by_label_contains("No favourites yet");
    harness.get_by_label("Memes").click();
    harness.run();

    sound_menu(&mut harness, "Beep", "Add to favourites");
    harness.get_by_label("★ Beep");
    open_favourites(&mut harness);
    harness.get_by_label("1 favourite");
    assert!(harness.query_by_label("Air horn · Memes").is_none());
    harness.get_by_label("★ Beep · Memes").click();
    harness.run();
    assert!(peak(&out.render(1024).local) > 0.1, "a favourite plays");

    sound_menu(&mut harness, "★ Beep · Memes", "Remove from favourites");
    harness.get_by_label_contains("No favourites yet");
    harness.get_by_label("Memes").click();
    harness.run();
    harness.get_by_label("Beep");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn stars_survive_a_restart_and_unstarring_drops_the_saved_entry() {
    let root = temp("restart");
    let config = two_tabs(&root);
    {
        let (mut harness, _out) = app(&config);
        sound_menu(&mut harness, "Beep", "Add to favourites");
        search(&mut harness, "victory");
        sound_menu(&mut harness, "Victory · Games", "Add to favourites");
        harness.get_by_label("★ Victory · Games");
    }
    let starred = |file: &str| SoundConfig {
        favourite: true,
        ..SoundConfig::new(file)
    };
    let expected = vec![vec![starred("Beep.wav")], vec![starred("Victory.wav")]];
    assert_eq!(saved_sounds(&config), expected);

    let (mut harness, _out) = app(&config);
    harness.get_by_label("★ Beep");
    open_favourites(&mut harness);
    harness.get_by_label("2 favourites");
    harness.get_by_label("★ Beep · Memes");
    harness.get_by_label("★ Victory · Games");

    sound_menu(&mut harness, "★ Beep · Memes", "Remove from favourites");
    assert_eq!(
        saved_sounds(&config),
        vec![vec![], vec![starred("Victory.wav")]]
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_starred_sound_that_cannot_play_can_still_be_unstarred() {
    let root = temp("broken-star");
    let config = two_tabs(&root);
    {
        let (mut harness, _out) = app(&config);
        sound_menu(&mut harness, "Beep", "Add to favourites");
    }
    let corrupt =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ezsb-audio/tests/fixtures/corrupt.mp3");
    std::fs::copy(corrupt, root.join("memes/Beep.wav")).unwrap();

    let (mut harness, out) = app(&config);
    open_favourites(&mut harness);
    harness.get_by_label("★ Beep (can't play) · Memes").click();
    harness.run();
    assert_eq!(
        peak(&out.render(1024).local),
        0.0,
        "a broken sound stays silent"
    );

    sound_menu(
        &mut harness,
        "★ Beep (can't play) · Memes",
        "Remove from favourites",
    );
    harness.get_by_label_contains("No favourites yet");
    assert_eq!(saved_sounds(&config), vec![vec![], vec![]]);
    std::fs::remove_dir_all(&root).unwrap();
}
